<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Delete;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Post;
use ApiPlatform\Metadata\Put;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use App\Json;
use App\Tournament\Access;
use App\Tournament\Competition;
use App\Tournament\Matches;
use App\Tournament\Rules;
use App\Tournament\Standings;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new Post('/tournaments/{tournament_id}/stages', name: 'createStage'),
    new Get('/stages/{stage_id}', name: 'getStage'),
    new Put('/stages/{stage_id}', name: 'replaceStage'),
    new Delete('/stages/{stage_id}', name: 'deleteStage'),
    new Post('/stages/{stage_id}/transitions', name: 'transitionStage'),
    new Get('/stages/{stage_id}/seeds', name: 'getStageSeeds'),
    new Put('/stages/{stage_id}/seeds', name: 'setStageSeeds'),
    new Post('/stages/{stage_id}/rounds', name: 'generateRound'),
    new Delete('/stages/{stage_id}/rounds/{round}', name: 'cancelRound'),
    new Get('/stages/{stage_id}/standings', name: 'getStandings'),
    new GetCollection('/stages/{stage_id}/matches', name: 'listMatches'),
])]
final class Stages extends Endpoints
{
    private const array TRANSITIONS = ['pending' => ['ready'], 'ready' => ['pending', 'completed'], 'running' => ['completed'], 'completed' => ['running']];

    public function __construct(
        private readonly Db $db,
        private readonly Access $access,
        private readonly Competition $competition,
        private readonly Standings $standings,
        private readonly Matches $matches,
    ) {
    }

    public function createStage(Call $call): Response
    {
        $tournamentId = $call->id('tournament_id');
        $id = Db::id();
        $this->db->atomic(function () use ($call, $tournamentId, $id): void {
            $tournament = $this->access->write($call, $tournamentId, Access::ORGANIZER);
            self::requireNotStarted($tournament);
            $input = $call->body();
            $this->db->insert('stages', [
                'id' => $id,
                'tournament_id' => $tournamentId,
                'position' => 1 + \count($this->siblings($tournamentId)),
                ...self::columns($input),
            ]);
            $this->check($tournament, $input);
        });

        return Reply::created($this->view($id), '/stages/'.$id);
    }

    public function getStage(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->access->read($call, $this->access->tournamentOf('stages', $id));

        return Reply::ok($this->view($id));
    }

    public function replaceStage(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->db->atomic(function () use ($call, $id): void {
            [$tournament, $stage] = $this->write($call, $id);
            $input = $call->body();
            $call->checkVersion($stage->int('version'));
            if ('pending' !== $stage->string('state') || \in_array($tournament->string('state'), ['completed', 'cancelled'], true)) {
                throw Problem::conflict('stage-locked');
            }
            $this->db->update('stages', self::columns($input), ['id' => $id]);
            $this->check($tournament, $input);
        });

        return Reply::ok($this->view($id));
    }

    public function deleteStage(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->db->atomic(function () use ($call, $id): void {
            [$tournament, $stage] = $this->write($call, $id);
            self::requireNotStarted($tournament);
            $this->db->run('DELETE FROM stages WHERE id = :id', ['id' => $id]);
            $this->db->run(
                'UPDATE stages SET position = position - 1, version = version + 1, updated_at = now() WHERE tournament_id = :id AND position > :position',
                ['id' => $tournament->string('id'), 'position' => $stage->int('position')],
            );
        });

        return Reply::none();
    }

    public function transitionStage(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->db->atomic(function () use ($call, $id): void {
            [$tournament, $stage] = $this->write($call, $id);
            Access::requireRunning($tournament);
            $to = $call->body()->string('to');
            if (!\in_array($to, self::TRANSITIONS[$stage->string('state')] ?? [], true)) {
                throw Problem::conflict('invalid-transition');
            }
            match ($to) {
                'ready' => $this->competition->generate($stage, $tournament),
                'pending' => $this->competition->cancelGeneration($stage),
                'completed' => $this->competition->close($stage, $tournament),
                default => $this->competition->reopen($stage, $tournament),
            };
        });

        return Reply::ok($this->view($id));
    }

    public function getStageSeeds(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->access->read($call, $this->access->tournamentOf('stages', $id));

        return Reply::ok($this->seeds($id));
    }

    public function setStageSeeds(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->db->atomic(function () use ($call, $id): void {
            [$tournament, $stage] = $this->write($call, $id);
            $input = $call->body();
            if ('pending' !== $stage->string('state') || \in_array($tournament->string('state'), ['completed', 'cancelled'], true)) {
                throw Problem::conflict('stage-locked');
            }
            $entries = $this->competition->seeds($id);
            if ([] === $entries) {
                throw Problem::conflict('stage-not-complete', 'Les participants de cette étape ne sont pas encore connus.');
            }
            $this->competition->setSeeds($stage, Entries::order($input, $entries));
        });

        return Reply::ok($this->seeds($id));
    }

    public function generateRound(Call $call): Response
    {
        $id = $call->id('stage_id');
        $round = $this->db->atomic(function () use ($call, $id): int {
            [$tournament, $stage] = $this->write($call, $id);
            Access::requireRunning($tournament);

            return $this->competition->nextRound($stage, $tournament);
        });

        return Reply::ok(['items' => array_map(Matches::view(...), $this->matches->ofStage($id, 'AND m.round = :round ORDER BY sort', ['round' => $round]))], 201);
    }

    public function cancelRound(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->db->atomic(function () use ($call, $id): void {
            [$tournament, $stage] = $this->write($call, $id);
            Access::requireRunning($tournament);
            $round = $call->request->attributes->get('round');
            $this->competition->cancelRound($stage, $tournament, is_numeric($round) ? (int) $round : throw Problem::notFound());
        });

        return Reply::none();
    }

    public function getStandings(Call $call): Response
    {
        $id = $call->id('stage_id');
        $tournament = $this->access->read($call, $this->access->tournamentOf('stages', $id));

        return Reply::ok($this->standings->view($this->read($id), $tournament->json('ruleset')));
    }

    public function listMatches(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->access->read($call, $this->access->tournamentOf('stages', $id));
        $round = $call->text('round');
        $rows = $this->matches->ofStage(
            $id,
            'AND (CAST(:state AS text) IS NULL OR m.state = :state)
             AND (CAST(:round AS integer) IS NULL OR m.round = :round)
             AND (CAST(:entry AS uuid) IS NULL OR EXISTS (SELECT 1 FROM match_slots x WHERE x.match_id = m.id AND x.entry_id = CAST(:entry AS uuid)))
             AND (CAST(:sort AS text) IS NULL OR '.Matches::ORDER.' > CAST(:sort AS text) COLLATE "C")
             ORDER BY sort LIMIT :rows',
            [
                'state' => $call->text('state'),
                'round' => null === $round ? null : (int) $round,
                'entry' => $call->text('entry_id'),
                'rows' => $call->limit() + 1,
                ...Page::after($call, ['sort']),
            ],
        );

        return Reply::ok(Page::of($rows, $call->limit(), Matches::view(...), ['sort']));
    }

    /** @return array{Fields, Fields} tournoi verrouillé et étape */
    private function write(Call $call, string $id): array
    {
        $tournament = $this->access->write($call, $this->access->tournamentOf('stages', $id), Access::ORGANIZER);

        return [$tournament, $this->read($id)];
    }

    private function read(string $id): Fields
    {
        return $this->db->one(View::STAGE.' WHERE s.id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    /** @return array<string, mixed> */
    private function view(string $id): array
    {
        $ruleset = $this->db->one('SELECT t.ruleset FROM tournaments t JOIN stages s ON s.tournament_id = t.id WHERE s.id = :id', ['id' => $id]) ?? throw Problem::notFound();

        return View::stage($this->read($id), $ruleset->json('ruleset'));
    }

    /** @return array<string, mixed> */
    private function seeds(string $id): array
    {
        return ['items' => array_map(Entries::seed(...), $this->db->all(
            "SELECT s.seed, e.id, e.display_name FROM stage_entries s JOIN entries e ON e.id = s.entry_id JOIN stages x ON x.id = s.stage_id
             WHERE s.stage_id = :id AND (s.status <> 'withdrawn' OR x.state <> 'pending') ORDER BY s.seed",
            ['id' => $id],
        ))];
    }

    /** @return list<Fields> */
    private function siblings(string $tournament): array
    {
        return $this->db->all('SELECT * FROM stages WHERE tournament_id = :id ORDER BY position', ['id' => $tournament]);
    }

    /**
     * Avant le démarrage, seule l'étape reçue est contrôlée : en ajouter une puis régler la qualification de la
     * précédente demande deux requêtes. La suite entière l'est à l'ouverture des inscriptions et au démarrage.
     */
    private function check(Fields $tournament, Fields $input): void
    {
        $ruleset = $tournament->json('ruleset');
        if ('in_progress' === $tournament->string('state')) {
            Rules::checkStored($this->siblings($tournament->string('id')), $ruleset);
        } else {
            Rules::checkStage($input, $ruleset, null, '');
        }
    }

    private static function requireNotStarted(Fields $tournament): void
    {
        if (!\in_array($tournament->string('state'), ['draft', 'registration_open', 'registration_closed'], true)) {
            throw Problem::conflict('tournament-locked');
        }
    }

    /** @return array<string, string|null> */
    private static function columns(Fields $input): array
    {
        $qualification = $input->array('qualification');

        return [
            'name' => $input->string('name'),
            'type' => $input->string('type'),
            'config' => json_encode(Json::config($input->array('config')), Reply::JSON),
            'qualification' => [] === $qualification ? null : Json::object($qualification),
        ];
    }
}
