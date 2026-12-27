<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Post;
use App\Db\Db;
use App\Engine\StageConfig;
use App\Engine\StageType;
use App\Fields;
use App\Http\Call;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use App\Tournament\Access;
use App\Tournament\Competition;
use App\Tournament\LadderStore;
use App\Tournament\Participants;
use App\Tournament\Rules;
use Symfony\Component\HttpFoundation\Response;

/** Défis d'un ladder (formats/ladder.md). */
#[ApiResource(operations: [
    new GetCollection('/stages/{stage_id}/challenges', name: 'listChallenges'),
    new Post('/stages/{stage_id}/challenges', name: 'createChallenge'),
    new Get('/challenges/{challenge_id}', name: 'getChallenge'),
    new Post('/challenges/{challenge_id}/responses', name: 'respondToChallenge'),
])]
final class Challenges extends Endpoints
{
    private const string CHALLENGE = <<<'SQL'
        SELECT c.*, a.display_name AS challenger_name, b.display_name AS challenged_name
        FROM challenges c JOIN entries a ON a.id = c.challenger_entry_id JOIN entries b ON b.id = c.challenged_entry_id
        SQL;

    public function __construct(
        private readonly Db $db,
        private readonly Access $access,
        private readonly Participants $participants,
        private readonly LadderStore $ladders,
    ) {
    }

    public function listChallenges(Call $call): Response
    {
        $id = $call->id('stage_id');
        $this->access->read($call, $this->access->tournamentOf('stages', $id));
        $rows = $this->db->all(
            self::CHALLENGE.' WHERE c.stage_id = :stage AND (CAST(:state AS text) IS NULL OR c.state = :state)
               AND (CAST(:entry AS uuid) IS NULL OR CAST(:entry AS uuid) IN (c.challenger_entry_id, c.challenged_entry_id))
               AND (CAST(:created_at AS timestamptz) IS NULL OR (c.created_at, c.id) < (CAST(:created_at AS timestamptz), CAST(:id AS uuid)))
             ORDER BY c.created_at DESC, c.id DESC LIMIT :rows',
            [
                'stage' => $id, 'state' => $call->text('state'), 'entry' => $call->text('entry_id'),
                'rows' => $call->limit() + 1, ...Page::after($call, ['created_at', 'id']),
            ],
        );

        return Reply::ok(Page::of($rows, $call->limit(), self::view(...), ['created_at', 'id']));
    }

    public function getChallenge(Call $call): Response
    {
        $id = $call->id('challenge_id');
        $this->access->read($call, $this->access->tournamentOf('challenges', $id));

        return Reply::ok(self::view($this->one($id)));
    }

    public function createChallenge(Call $call): Response
    {
        $stageId = $call->id('stage_id');
        $id = Db::id();
        $this->db->atomic(function () use ($call, $stageId, $id): void {
            $tournament = $this->access->lock($call, $this->access->tournamentOf('stages', $stageId));
            $stage = $this->stage($stageId);
            $input = $call->body();
            $challenged = $input->string('challenged_entry_id');
            $challenger = $this->mine($call, $stageId, $challenged) ?? throw Problem::forbidden();
            Access::requireRunning($tournament);
            Competition::requireOpen($stage);
            if (null === $this->db->one("SELECT 1 FROM stage_entries WHERE stage_id = :stage AND entry_id = :entry AND status = 'active'", ['stage' => $stageId, 'entry' => $challenged])) {
                throw Problem::field('/challenged_entry_id', 'Ce participant ne joue pas dans ce ladder.');
            }
            self::checkDate($input);
            $config = $this->config($stage, $tournament);
            $this->checkLimits($stageId, $challenger, $challenged, $config);
            $this->db->run(
                'INSERT INTO challenges (id, stage_id, challenger_entry_id, challenged_entry_id, awaiting_entry_id, proposed_for, message, expires_at)
                 VALUES (:id, :stage, :challenger, :challenged, :challenged, :proposed_for, :message, now() + make_interval(hours => CAST(:hours AS integer)))',
                [
                    'id' => $id, 'stage' => $stageId, 'challenger' => $challenger, 'challenged' => $challenged,
                    'proposed_for' => $input->string('proposed_for'), 'message' => $input->optionalString('message') ?? '',
                    'hours' => $config->optionalInt('challenge_expiry_hours'),
                ],
            );
        });

        return Reply::created(self::view($this->one($id)), '/challenges/'.$id);
    }

    public function respondToChallenge(Call $call): Response
    {
        $id = $call->id('challenge_id');
        $this->db->atomic(function () use ($call, $id): void {
            $tournament = $this->access->lock($call, $this->access->tournamentOf('challenges', $id));
            $challenge = $this->one($id);
            $input = $call->body();
            $action = $input->string('action');
            $isChallenger = $this->controls($call, $challenge->string('challenger_entry_id'));
            $isChallenged = $this->controls($call, $challenge->string('challenged_entry_id'));
            if ((!$isChallenger && !$isChallenged) || ('cancel' === $action && !$isChallenger)) {
                throw Problem::forbidden();
            }
            if ('proposed' !== $challenge->string('state')) {
                throw Problem::conflict('invalid-transition');
            }
            Access::requireRunning($tournament);
            $awaitsChallenger = $challenge->string('awaiting_entry_id') === $challenge->string('challenger_entry_id');
            if ('cancel' !== $action && !($awaitsChallenger ? $isChallenger : $isChallenged)) {
                throw Problem::conflict('not-your-turn');
            }
            $this->respond($challenge, $tournament, $input, $action);
        });

        return Reply::ok(self::view($this->one($id)));
    }

    private function respond(Fields $challenge, Fields $tournament, Fields $input, string $action): void
    {
        $stage = $this->stage($challenge->string('stage_id'));
        $columns = null === $input->optionalString('message') ? [] : ['message' => $input->string('message')];
        switch ($action) {
            case 'accept':
                Competition::requireOpen($stage);
                $columns['state'] = 'accepted';
                $columns['match_id'] = $this->ladders->createMatch(
                    $stage,
                    $tournament->json('ruleset')->int('best_of'),
                    $challenge->string('challenger_entry_id'),
                    $challenge->string('challenged_entry_id'),
                    $challenge->string('proposed_for'),
                );
                break;
            case 'counter':
                if (null === $input->optionalString('proposed_for')) {
                    throw Problem::field('/proposed_for', 'Date obligatoire pour une contre-proposition.');
                }
                self::checkDate($input);
                $columns['proposed_for'] = $input->string('proposed_for');
                $columns['awaiting_entry_id'] = $challenge->string('awaiting_entry_id') === $challenge->string('challenger_entry_id')
                    ? $challenge->string('challenged_entry_id')
                    : $challenge->string('challenger_entry_id');
                $hours = $this->config($stage, $tournament)->optionalInt('challenge_expiry_hours');
                // L'autre camp dispose à son tour du délai de réponse complet.
                $columns['expires_at'] = null === $hours ? null : new \DateTimeImmutable("+$hours hours")->format(\DATE_ATOM);
                break;
            default:
                $columns['state'] = 'cancel' === $action ? 'cancelled' : 'declined';
        }
        $this->db->update('challenges', $columns, ['id' => $challenge->string('id')]);
    }

    private static function checkDate(Fields $input): void
    {
        if (new \DateTimeImmutable($input->string('proposed_for')) <= new \DateTimeImmutable()) {
            throw Problem::field('/proposed_for', 'La date doit être à venir.');
        }
    }

    private function checkLimits(string $stage, string $challenger, string $challenged, Fields $config): void
    {
        $pair = ['stage' => $stage, 'a' => $challenger, 'b' => $challenged];
        $between = 'EXISTS (SELECT 1 FROM match_slots x WHERE x.match_id = m.id AND x.entry_id = :a) AND EXISTS (SELECT 1 FROM match_slots y WHERE y.match_id = m.id AND y.entry_id = :b)';
        if (null !== $this->db->one(
            "SELECT 1 FROM challenges WHERE stage_id = :stage AND state = 'proposed'
               AND ((challenger_entry_id = :a AND challenged_entry_id = :b) OR (challenger_entry_id = :b AND challenged_entry_id = :a))
             UNION ALL SELECT 1 FROM matches m WHERE m.stage_id = :stage AND m.state NOT IN ('completed', 'cancelled') AND $between LIMIT 1",
            $pair,
        )) {
            throw Problem::conflict('challenge-already-open');
        }
        $limit = $config->optionalInt('max_open_challenges');
        foreach (null === $limit ? [] : [$challenger, $challenged] as $entry) {
            $open = $this->db->one(
                "SELECT count(*) AS total FROM challenges WHERE stage_id = :stage AND state = 'proposed' AND :entry IN (challenger_entry_id, challenged_entry_id)",
                ['stage' => $stage, 'entry' => $entry],
            );
            if (null !== $open && $open->int('total') >= $limit) {
                throw Problem::conflict('challenge-limit-reached');
            }
        }
        $gap = $config->optionalInt('max_rating_gap');
        if (null !== $gap && null !== $this->db->one(
            'SELECT 1 FROM ladder_ratings a, ladder_ratings b
             WHERE a.stage_id = :stage AND b.stage_id = :stage AND a.entry_id = :a AND b.entry_id = :b AND abs(a.rating - b.rating) > :gap',
            $pair + ['gap' => $gap],
        )) {
            throw Problem::conflict('rating-gap-too-large');
        }
        $hours = $config->optionalInt('rematch_cooldown_hours');
        if (null !== $hours && null !== $this->db->one(
            "SELECT 1 FROM matches m WHERE m.stage_id = :stage AND m.state = 'completed' AND m.completed_at > now() - make_interval(hours => :hours) AND $between LIMIT 1",
            $pair + ['hours' => $hours],
        )) {
            throw Problem::conflict('rematch-too-soon');
        }
    }

    /** Participant actif de ce ladder au nom duquel cette personne peut agir. */
    private function mine(Call $call, string $stage, string $except): ?string
    {
        $entries = $this->participants->all(
            "e.id IN (SELECT entry_id FROM stage_entries WHERE stage_id = :stage AND status = 'active') AND e.id <> :except
             AND (e.player_id = CAST(:player AS uuid) OR EXISTS (SELECT 1 FROM entry_members m WHERE m.entry_id = e.id AND m.player_id = CAST(:player AS uuid))
                  OR e.team_id IN (SELECT id FROM teams WHERE owner_player_id = CAST(:player AS uuid))
                  OR e.team_id IN (SELECT team_id FROM team_members WHERE player_id = CAST(:player AS uuid)))
             ORDER BY e.created_at, e.id",
            ['stage' => $stage, 'except' => $except, 'player' => $call->me()->player],
        );

        return array_find($entries, fn (Fields $entry): bool => $this->participants->controls($call->me(), $entry))?->string('id');
    }

    private function controls(Call $call, string $entry): bool
    {
        return $this->participants->controls($call->me(), $this->participants->one($entry));
    }

    /** Une étape d'un autre type n'a pas de défi. */
    private function stage(string $id): Fields
    {
        $stage = $this->db->one('SELECT * FROM stages WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound();

        return Competition::isLadder($stage) ? $stage : throw Problem::conflict('invalid-transition', 'Cette étape n\'est pas un ladder.');
    }

    private function config(Fields $stage, Fields $tournament): Fields
    {
        return new Fields(StageConfig::complete(StageType::Ladder, $stage->json('config')->values, Rules::engine($tournament->json('ruleset'))));
    }

    private function one(string $id): Fields
    {
        return $this->db->one(self::CHALLENGE.' WHERE c.id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    /** @return array<string, mixed> */
    private static function view(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'stage_id' => $row->string('stage_id'),
            'challenger' => ['id' => $row->string('challenger_entry_id'), 'display_name' => $row->string('challenger_name')],
            'challenged' => ['id' => $row->string('challenged_entry_id'), 'display_name' => $row->string('challenged_name')],
            'awaiting_entry_id' => $row->string('awaiting_entry_id'),
            'state' => $row->string('state'),
            'proposed_for' => $row->time('proposed_for'),
            'message' => $row->string('message'),
            'expires_at' => $row->optionalTime('expires_at'),
            'match_id' => $row->optionalString('match_id'),
            'created_at' => $row->time('created_at'),
        ];
    }
}
