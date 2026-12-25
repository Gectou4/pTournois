<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Patch;
use ApiPlatform\Metadata\Post;
use ApiPlatform\Metadata\Put;
use App\Db\Db;
use App\Engine\Result;
use App\Fields;
use App\Http\Call;
use App\Http\Problem;
use App\Http\Reply;
use App\Tournament\Access;
use App\Tournament\Competition;
use App\Tournament\Matches;
use App\Tournament\Participants;
use App\Tournament\Veto;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new Get('/matches/{match_id}', name: 'getMatch'),
    new Patch('/matches/{match_id}', name: 'scheduleMatch'),
    new Post('/matches/{match_id}/start', name: 'startMatch'),
    new Post('/matches/{match_id}/transitions', name: 'transitionMatch'),
    new GetCollection('/matches/{match_id}/reports', name: 'listReports'),
    new Post('/matches/{match_id}/reports', name: 'reportScore'),
    new Put('/matches/{match_id}/result', name: 'setResult'),
    new Post('/matches/{match_id}/vetoes', name: 'vetoMap'),
])]
final class Encounters extends Endpoints
{
    public function __construct(
        private readonly Db $db,
        private readonly Access $access,
        private readonly Matches $matches,
        private readonly Competition $competition,
        private readonly Participants $participants,
        private readonly Veto $veto,
    ) {
    }

    public function getMatch(Call $call): Response
    {
        $id = $call->id('match_id');
        $this->access->read($call, $this->access->tournamentOf('matches', $id));

        return $this->reply($id);
    }

    public function scheduleMatch(Call $call): Response
    {
        return $this->change($call, function (Fields $tournament, Fields $match) use ($call): void {
            $this->requireReferee($call, $tournament);
            $input = $call->body();
            $call->checkVersion($match->int('version'));
            if (\in_array($match->string('state'), ['completed', 'cancelled'], true)) {
                throw Problem::conflict('invalid-transition');
            }
            $this->db->update('matches', ['scheduled_at' => $input->optionalString('scheduled_at')], ['id' => $match->string('id')]);
        });
    }

    public function startMatch(Call $call): Response
    {
        return $this->change($call, function (Fields $tournament, Fields $match) use ($call): void {
            // Un ladder vit sans arbitre : ses joueurs lancent eux-mêmes leurs rencontres.
            if ('ladder' !== $match->string('group_kind') || null === $this->participants->slotOf($call->identity, $match)) {
                $this->requireReferee($call, $tournament);
            }
            $this->competition->start($match);
        });
    }

    public function transitionMatch(Call $call): Response
    {
        return $this->change($call, function (Fields $tournament, Fields $match) use ($call): void {
            $this->requireReferee($call, $tournament);
            $input = $call->body();
            $call->checkVersion($match->int('version'));
            $reason = $this->reason($match, $input);
            if ('ready' === $input->string('to')) {
                $this->competition->reset($match, $tournament);
            } else {
                $this->competition->cancel($match, $tournament);
            }
            $this->log($call, $match, $reason);
        });
    }

    public function listReports(Call $call): Response
    {
        $id = $call->id('match_id');
        $tournament = $this->access->read($call, $this->access->tournamentOf('matches', $id));
        if (!Access::has($call, $tournament, Access::REFEREE) && null === $this->participants->slotOf($call->identity, $this->matches->one($id))) {
            throw Problem::forbidden();
        }

        return Reply::ok(['items' => array_map(
            static fn (Fields $row): array => [
                'slot' => $row->int('slot'),
                'games' => array_map(static fn (Fields $game): array => $game->values, Competition::reported($row)),
                'evidence_url' => $row->optionalString('evidence_url'),
                'note' => $row->string('note'),
                'created_at' => $row->time('created_at'),
            ],
            $this->db->all('SELECT * FROM score_reports WHERE match_id = :id ORDER BY slot', ['id' => $id]),
        )]);
    }

    public function reportScore(Call $call): Response
    {
        return $this->change($call, function (Fields $tournament, Fields $match) use ($call): void {
            $slot = $this->participants->slotOf($call->identity, $match) ?? throw Problem::forbidden();
            $this->competition->report($match, $tournament, $slot, $call->me(), $call->body());
        });
    }

    public function setResult(Call $call): Response
    {
        return $this->change($call, function (Fields $tournament, Fields $match) use ($call): void {
            $this->requireReferee($call, $tournament);
            $input = $call->body();
            $call->checkVersion($match->int('version'));
            $reason = $this->reason($match, $input);
            if ($input->has('games')) {
                $games = $input->children('games');
                $this->competition->checkGames($match, $tournament, $games);
                $this->competition->record($match, $tournament, Competition::played($games), $games);
            } else {
                $forfeits = [];
                foreach (array_keys($input->array('forfeits')) as $i) {
                    $forfeits[] = $input->child('forfeits')->int((string) $i);
                }
                sort($forfeits);
                $this->competition->record($match, $tournament, Result::forfeit($forfeits), null);
            }
            $this->log($call, $match, $reason);
        });
    }

    public function vetoMap(Call $call): Response
    {
        return $this->change($call, function (Fields $tournament, Fields $match) use ($call): void {
            $slot = $this->participants->slotOf($call->identity, $match) ?? throw Problem::forbidden();
            $this->veto->apply($match, $tournament->json('ruleset'), $slot, $call->body()->string('map_id'));
        });
    }

    /** @param \Closure(Fields, Fields): void $change reçoit le tournoi verrouillé et la rencontre */
    private function change(Call $call, \Closure $change): Response
    {
        $id = $call->id('match_id');
        $this->db->atomic(function () use ($call, $id, $change): void {
            $tournament = $this->access->lock($call, $this->access->tournamentOf('matches', $id));
            $match = $this->matches->one($id);
            // Les droits passent avant l'état : un tiers n'apprend rien du tournoi.
            if ('in_progress' !== $tournament->string('state') && !Access::has($call, $tournament, Access::REFEREE)) {
                throw Problem::forbidden();
            }
            Access::requireRunning($tournament);
            $change($tournament, $match);
        });

        return $this->reply($id);
    }

    private function requireReferee(Call $call, Fields $tournament): void
    {
        if (!Access::has($call, $tournament, Access::REFEREE)) {
            throw Problem::forbidden();
        }
    }

    /** Motif, obligatoire pour revenir sur une rencontre terminée. */
    private function reason(Fields $match, Fields $input): ?string
    {
        $reason = $input->optionalString('reason');
        if (null === $reason && 'completed' === $match->string('state')) {
            throw Problem::field('/reason', 'Motif obligatoire pour une rencontre terminée.');
        }

        return $reason;
    }

    private function log(Call $call, Fields $match, ?string $reason): void
    {
        if (null !== $reason && 'completed' === $match->string('state')) {
            $this->competition->logCorrection($match, $this->matches->one($match->string('id')), $call->me()->account, $reason);
        }
    }

    private function reply(string $id): Response
    {
        return Reply::ok(Matches::view($this->matches->one($id)));
    }
}
