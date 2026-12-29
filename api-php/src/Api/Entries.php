<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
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
use App\Tournament\Access;
use App\Tournament\Competition;
use App\Tournament\LadderStore;
use App\Tournament\Lifecycle;
use App\Tournament\Participants;
use Random\Randomizer;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new GetCollection('/tournaments/{tournament_id}/entries', name: 'listEntries'),
    new Post('/tournaments/{tournament_id}/entries', name: 'createEntry'),
    new Put('/tournaments/{tournament_id}/seeds', name: 'setSeeds'),
    new Get('/entries/{entry_id}', name: 'getEntry'),
    new Put('/entries/{entry_id}/roster', name: 'setRoster'),
    new Post('/entries/{entry_id}/transitions', name: 'transitionEntry'),
])]
final class Entries extends Endpoints
{
    /** Champ du corps attendu pour chaque type de participation. */
    private const array SUBJECT = ['solo' => 'player_id', 'team' => 'team_id', 'coop' => 'display_name'];
    private const array TRANSITIONS = [
        'pending' => ['accepted', 'waitlisted', 'rejected', 'withdrawn'],
        'waitlisted' => ['accepted', 'withdrawn'],
        'accepted' => ['checked_in', 'withdrawn'],
        'checked_in' => ['withdrawn'],
        'active' => ['withdrawn', 'disqualified'],
        'disqualified' => ['active'],
    ];
    private const array BEFORE_START = ['draft', 'registration_open', 'registration_closed'];

    public function __construct(
        private readonly Db $db,
        private readonly Access $access,
        private readonly Participants $participants,
        private readonly Lifecycle $lifecycle,
        private readonly Competition $competition,
        private readonly LadderStore $ladders,
    ) {
    }

    public function listEntries(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $this->access->read($call, $id);
        $rows = $this->participants->all(
            'e.tournament_id = :tournament AND (CAST(:state AS text) IS NULL OR e.state = :state)
               AND (CAST(:created_at AS timestamptz) IS NULL OR (e.created_at, e.id) > (CAST(:created_at AS timestamptz), CAST(:id AS uuid)))
             ORDER BY e.created_at, e.id LIMIT :rows',
            ['tournament' => $id, 'state' => $call->text('state'), 'rows' => $call->limit() + 1, ...Page::after($call, ['created_at', 'id'])],
        );

        return Reply::ok(Page::of($rows, $call->limit(), $this->participants->view(...), ['created_at', 'id']));
    }

    public function createEntry(Call $call): Response
    {
        $tournamentId = $call->id('tournament_id');
        $entry = $this->db->atomic(function () use ($call, $tournamentId): string {
            $tournament = $this->access->lock($call, $tournamentId);
            $input = $call->body();
            $kind = $tournament->string('participation');
            if (!$input->has(self::SUBJECT[$kind])) {
                throw Problem::field('/'.self::SUBJECT[$kind], 'Champ obligatoire pour ce tournoi.');
            }
            $ladder = $this->openLadder($tournament);
            if ('registration_open' !== $tournament->string('state') && null === $ladder) {
                throw Problem::conflict('registration-closed');
            }

            return $this->register($call, $tournament, $input, $kind, $ladder);
        });

        return Reply::created($this->participants->view($this->participants->one($entry)), '/entries/'.$entry);
    }

    private function register(Call $call, Fields $tournament, Fields $input, string $kind, ?Fields $ladder): string
    {
        $tournamentId = $tournament->string('id');
        $player = 'solo' === $kind ? $input->string('player_id') : null;
        $team = 'team' === $kind ? $input->string('team_id') : null;
        $name = match ($kind) {
            'solo' => $this->db->one('SELECT handle AS name FROM players WHERE id = :id', ['id' => $player])?->string('name')
                ?? throw Problem::field('/player_id', 'Joueur inconnu.'),
            'team' => $this->db->one('SELECT name FROM teams WHERE id = :id AND archived_at IS NULL', ['id' => $team])?->string('name')
                ?? throw Problem::field('/team_id', 'Équipe inconnue ou dissoute.'),
            default => $input->string('display_name'),
        };
        $organizer = Access::has($call, $tournament, Access::ORGANIZER);
        $isMember = 'coop' === $kind
            ? null !== $call->me()->player && array_any($input->children('members'), static fn (Fields $member): bool => $member->string('player_id') === $call->me()->player)
            : $this->participants->controls($call->me(), new Fields(['kind' => $kind, 'player_id' => $player, 'team_id' => $team]));
        if (!$organizer && (!$isMember || 'invite' === $tournament->string('registration_mode'))) {
            throw Problem::forbidden();
        }

        $id = $this->previous($tournamentId, $player, $team);
        $roster = $this->participants->roster($tournament, $kind, $player, $team, $input->has('members') ? $input : null);
        $state = match (true) {
            !$organizer && 'approval' === $tournament->string('registration_mode') => 'pending',
            $this->participants->isFull($tournament) => 'waitlisted',
            default => null === $ladder ? 'accepted' : 'active',
        };
        if (null === $id) {
            $id = Db::id();
            $this->db->insert('entries', [
                'id' => $id, 'tournament_id' => $tournamentId, 'kind' => $kind, 'player_id' => $player, 'team_id' => $team,
                'display_name' => $name, 'state' => $state,
            ]);
        } else {
            $this->db->update('entries', [
                'display_name' => $name, 'state' => $state, 'state_reason' => null, 'seed' => null, 'checked_in_at' => null, 'created_at' => Competition::now(),
            ], ['id' => $id]);
        }
        $this->participants->writeRoster($tournamentId, $id, $roster);
        if ('active' === $state && null !== $ladder) {
            $this->ladders->join($ladder, $id);
        }

        return $id;
    }

    /** Inscription retirée avant le démarrage, que l'on réutilise : la base n'en garde qu'une par joueur ou équipe. */
    private function previous(string $tournament, ?string $player, ?string $team): ?string
    {
        $row = $this->db->one(
            'SELECT e.id, e.state, EXISTS (SELECT 1 FROM stage_entries s WHERE s.entry_id = e.id) AS played FROM entries e
             WHERE e.tournament_id = :tournament AND (e.player_id = CAST(:player AS uuid) OR e.team_id = CAST(:team AS uuid))',
            ['tournament' => $tournament, 'player' => $player, 'team' => $team],
        );
        if (null === $row) {
            return null;
        }

        return 'withdrawn' === $row->string('state') && !$row->bool('played') ? $row->string('id') : throw Problem::conflict('player-already-entered');
    }

    /** Ladder en cours, qui accepte des inscriptions après le démarrage. */
    private function openLadder(Fields $tournament): ?Fields
    {
        return 'in_progress' !== $tournament->string('state') ? null : $this->db->one(
            "SELECT * FROM stages WHERE tournament_id = :id AND type = 'ladder' AND state IN ('ready', 'running')",
            ['id' => $tournament->string('id')],
        );
    }

    public function setSeeds(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $this->db->atomic(function () use ($call, $id): void {
            $tournament = $this->access->write($call, $id, Access::ORGANIZER);
            self::requireNotStarted($tournament);
            $accepted = $this->db->all("SELECT id FROM entries WHERE tournament_id = :id AND state IN ('accepted', 'checked_in') ORDER BY created_at, id", ['id' => $id]);
            $this->lifecycle->writeSeeds($id, self::order($call->body(), array_map(static fn (Fields $row): string => $row->string('id'), $accepted)));
        });

        return Reply::ok(['items' => array_map(self::seed(...), $this->db->all(
            'SELECT seed, id, display_name FROM entries WHERE tournament_id = :id AND seed IS NOT NULL ORDER BY seed',
            ['id' => $id],
        ))]);
    }

    /**
     * Ordre demandé, ou tiré au sort.
     *
     * @param list<string> $entries
     *
     * @return list<string>
     */
    public static function order(Fields $input, array $entries): array
    {
        if ('random' === $input->string('method')) {
            return new Randomizer()->shuffleArray($entries);
        }
        $order = $input->strings('entry_ids');
        if (\count($order) !== \count($entries) || [] !== array_diff($entries, $order)) {
            throw Problem::field('/entry_ids', 'Donner chaque participant, une seule fois.');
        }

        return $order;
    }

    /** @return array<string, mixed> */
    public static function seed(Fields $row): array
    {
        return ['seed' => $row->int('seed'), 'entry' => ['id' => $row->string('id'), 'display_name' => $row->string('display_name')]];
    }

    private static function requireNotStarted(Fields $tournament): void
    {
        if (!\in_array($tournament->string('state'), self::BEFORE_START, true)) {
            throw Problem::conflict('tournament-locked');
        }
    }

    public function getEntry(Call $call): Response
    {
        $id = $call->id('entry_id');
        $this->access->read($call, $this->access->tournamentOf('entries', $id));

        return Reply::ok($this->participants->view($this->participants->one($id)));
    }

    public function setRoster(Call $call): Response
    {
        $id = $call->id('entry_id');
        $this->db->atomic(function () use ($call, $id): void {
            $tournament = $this->access->lock($call, $this->access->tournamentOf('entries', $id));
            $entry = $this->participants->one($id);
            if (!Access::has($call, $tournament, Access::ORGANIZER)) {
                if (!$this->participants->controls($call->me(), $entry)) {
                    throw Problem::forbidden();
                }
                self::requireNotStarted($tournament);
            }
            if (\in_array($entry->string('state'), ['rejected', 'withdrawn', 'disqualified'], true) || \in_array($tournament->string('state'), ['completed', 'cancelled'], true)) {
                throw Problem::conflict('tournament-locked', 'Ce participant ne joue plus.');
            }
            $input = $call->body();
            $roster = $this->participants->roster($tournament, $entry->string('kind'), $entry->optionalString('player_id'), $entry->optionalString('team_id'), $input);
            $this->participants->writeRoster($tournament->string('id'), $id, $roster);
            $this->db->update('entries', [], ['id' => $id]);
        });

        return Reply::ok($this->participants->view($this->participants->one($id)));
    }

    public function transitionEntry(Call $call): Response
    {
        $id = $call->id('entry_id');
        $this->db->atomic(function () use ($call, $id): void {
            $tournament = $this->access->lock($call, $this->access->tournamentOf('entries', $id));
            $entry = $this->participants->one($id);
            $input = $call->body();
            $to = $input->string('to');
            $organizer = Access::has($call, $tournament, Access::ORGANIZER);
            if (!$organizer && (!\in_array($to, ['checked_in', 'withdrawn'], true) || !$this->participants->controls($call->me(), $entry))) {
                throw Problem::forbidden();
            }
            if (!\in_array($to, self::TRANSITIONS[$entry->string('state')] ?? [], true)) {
                throw Problem::conflict('invalid-transition');
            }
            if ('disqualified' === $to && null === $input->optionalString('reason')) {
                throw Problem::field('/reason', 'Motif obligatoire.');
            }
            $this->move($tournament, $entry, $to, $input->optionalString('reason'), $organizer);
        });

        return Reply::ok($this->participants->view($this->participants->one($id)));
    }

    private function move(Fields $tournament, Fields $entry, string $to, ?string $reason, bool $organizer): void
    {
        $id = $entry->string('id');
        $ladder = $this->openLadder($tournament);
        $playing = \in_array($entry->string('state'), ['active', 'disqualified'], true);
        if ($playing) {
            Access::requireRunning($tournament);
        } elseif (null === $ladder) {
            self::requireNotStarted($tournament);
        }
        $columns = ['state' => $to, 'state_reason' => $reason];
        switch ($to) {
            case 'accepted':
                $this->requireRoom($tournament);
                $columns['state'] = null === $ladder ? 'accepted' : 'active';
                break;
            case 'checked_in':
                self::checkCheckIn($tournament, $organizer);
                $columns['checked_in_at'] = Competition::now();
                break;
            case 'active':
                $this->requireRoom($tournament);
                $this->db->update('entries', $columns, ['id' => $id]);
                $this->competition->reinstate($id, $tournament);

                return;
            case 'rejected':
            case 'withdrawn':
            case 'disqualified':
                if (!$playing) {
                    $columns['seed'] = null;
                    $this->db->run('UPDATE entry_members SET active = false WHERE entry_id = :id', ['id' => $id]);
                }
                break;
        }
        $this->db->update('entries', $columns, ['id' => $id]);
        if ($playing) {
            $this->competition->withdraw($id, $tournament);
        } elseif ('active' === $columns['state'] && null !== $ladder) {
            $this->ladders->join($ladder, $id);
        }
    }

    private function requireRoom(Fields $tournament): void
    {
        if ($this->participants->isFull($tournament)) {
            throw Problem::conflict('invalid-transition', 'La capacité du tournoi est atteinte.');
        }
    }

    /** Un organisateur peut pointer quelqu'un hors de la fenêtre. */
    private static function checkCheckIn(Fields $tournament, bool $organizer): void
    {
        $opens = $tournament->optionalString('check_in_opens_at');
        $closes = $tournament->optionalString('check_in_closes_at');
        if (null === $opens || null === $closes) {
            throw Problem::conflict('invalid-transition', 'Ce tournoi n\'a pas de pointage.');
        }
        $now = new \DateTimeImmutable();
        if (!$organizer && ($now < new \DateTimeImmutable($opens) || $now >= new \DateTimeImmutable($closes))) {
            throw Problem::conflict('invalid-transition', 'Le pointage n\'est pas ouvert.');
        }
    }
}
