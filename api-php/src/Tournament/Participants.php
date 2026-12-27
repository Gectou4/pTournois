<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Auth\Identity;
use App\Db\Db;
use App\Fields;
use App\Http\Problem;
use App\Team\Membership;

/** Participants d'un tournoi : lecture, droits de leurs joueurs et rosters. */
final readonly class Participants
{
    /** États qui occupent une place dans la capacité. */
    public const string ACCEPTED = "('accepted', 'checked_in', 'active', 'eliminated', 'finished')";

    private const string ENTRY = <<<'SQL'
        SELECT e.*, COALESCE((SELECT json_agg(json_build_object('player_id', p.id, 'handle', p.handle, 'role', m.role) ORDER BY m.role, lower(p.handle))
            FROM entry_members m JOIN players p ON p.id = m.player_id WHERE m.entry_id = e.id), '[]')::text AS members
        FROM entries e
        SQL;

    public function __construct(private Db $db, private Membership $teams)
    {
    }

    public function one(string $id): Fields
    {
        return $this->db->one(self::ENTRY.' WHERE e.id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    /**
     * @param array<string, scalar|null> $parameters
     *
     * @return list<Fields>
     */
    public function all(string $conditions, array $parameters): array
    {
        return $this->db->all(self::ENTRY.' WHERE '.$conditions, $parameters);
    }

    /** Peut agir au nom de ce participant : le joueur, le propriétaire ou un capitaine de l'équipe, un membre du groupe coop. */
    public function controls(?Identity $identity, Fields $entry): bool
    {
        $player = $identity?->player;
        if (null === $player) {
            return false;
        }

        return match ($entry->string('kind')) {
            'solo' => $entry->optionalString('player_id') === $player,
            'team' => $this->teams->leads($identity, $entry->string('team_id')),
            default => array_any($this->members($entry), static fn (Fields $member): bool => $member->string('player_id') === $player),
        };
    }

    /** @return list<Fields> */
    private function members(Fields $entry): array
    {
        return new Fields(['members' => $entry->json('members')->values])->children('members');
    }

    /** Numéro de la place que cette personne représente dans la rencontre. */
    public function slotOf(?Identity $identity, Fields $match): ?int
    {
        foreach (Matches::slots($match) as $slot) {
            $entry = $slot->optionalString('entry_id');
            if (null !== $entry && $this->controls($identity, $this->one($entry))) {
                return $slot->int('number');
            }
        }

        return null;
    }

    /**
     * Roster demandé, ou celui que l'équipe donne par défaut.
     *
     * @param Fields      $tournament ligne du tournoi
     * @param Fields|null $input      corps qui porte `members` ; null : roster par défaut
     *
     * @return array<string, string> rôle par joueur
     */
    public function roster(Fields $tournament, string $kind, ?string $player, ?string $team, ?Fields $input): array
    {
        $substitutes = $tournament->json('ruleset')->optionalInt('substitutes') ?? 0;
        $available = null === $team ? null : $this->teamPlayers($team, $tournament->string('game_id'));
        if (null === $input) {
            if (null !== $player) {
                return [$player => 'starter'];
            }
            $starters = array_filter($available ?? [], static fn (string $role): bool => 'substitute' !== $role);

            return array_map(static fn (): string => 'starter', $starters)
                + array_map(static fn (): string => 'substitute', \array_slice(array_diff_key($available ?? [], $starters), 0, $substitutes));
        }
        $roster = [];
        $count = 0;
        foreach ($input->children('members') as $i => $member) {
            $id = $member->string('player_id');
            $detail = match (true) {
                isset($roster[$id]) => 'Joueur en double.',
                null !== $available && !isset($available[$id]) => 'Ce joueur n\'est pas un membre actif de l\'équipe.',
                'solo' === $kind && $id !== $player => 'Un participant solo ne compte que son joueur.',
                null === $this->db->one('SELECT 1 FROM players WHERE id = :id', ['id' => $id]) => 'Joueur inconnu.',
                'substitute' === $member->string('role') && ++$count > $substitutes => 'Trop de remplaçants.',
                default => null,
            };
            if (null !== $detail) {
                throw Problem::field("/members/$i", $detail);
            }
            $roster[$id] = $member->string('role');
        }
        if ('solo' === $kind && [(string) $player => 'starter'] !== $roster) {
            throw Problem::field('/members', 'Un participant solo est son seul titulaire.');
        }

        return $roster;
    }

    /** @return array<string, string> rôle dans l'équipe, par joueur actif pour ce jeu */
    private function teamPlayers(string $team, string $game): array
    {
        $players = [];
        foreach ($this->db->all(
            // Un rôle propre au jeu l'emporte sur le rôle général.
            'SELECT player_id, role FROM team_members WHERE team_id = :team AND active AND (game_id IS NULL OR game_id = :game)
             ORDER BY game_id NULLS FIRST, joined_at',
            ['team' => $team, 'game' => $game],
        ) as $row) {
            $players[$row->string('player_id')] = $row->string('role');
        }

        return $players;
    }

    /** @param array<string, string> $roster */
    public function writeRoster(string $tournament, string $entry, array $roster): void
    {
        foreach (array_keys($roster) as $player) {
            if (null !== $this->db->one(
                'SELECT 1 FROM entry_members WHERE tournament_id = :tournament AND player_id = :player AND active AND entry_id <> :entry',
                ['tournament' => $tournament, 'player' => $player, 'entry' => $entry],
            )) {
                throw Problem::conflict('player-already-entered', 'Un joueur du roster est déjà inscrit avec un autre participant.');
            }
        }
        $this->db->run('DELETE FROM entry_members WHERE entry_id = :entry', ['entry' => $entry]);
        foreach ($roster as $player => $role) {
            $this->db->insert('entry_members', ['entry_id' => $entry, 'tournament_id' => $tournament, 'player_id' => $player, 'role' => $role]);
        }
    }

    public function isFull(Fields $tournament): bool
    {
        $capacity = $tournament->optionalInt('capacity');

        return null !== $capacity && $capacity <= ($this->db->one(
            'SELECT count(*) AS total FROM entries WHERE tournament_id = :id AND state IN '.self::ACCEPTED,
            ['id' => $tournament->string('id')],
        )?->int('total') ?? 0);
    }

    /** @return array<string, mixed> */
    public function view(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'tournament_id' => $row->string('tournament_id'),
            'kind' => $row->string('kind'),
            'player_id' => $row->optionalString('player_id'),
            'team_id' => $row->optionalString('team_id'),
            'display_name' => $row->string('display_name'),
            'state' => $row->string('state'),
            'state_reason' => $row->optionalString('state_reason'),
            'seed' => $row->optionalInt('seed'),
            'final_rank' => $row->optionalInt('final_rank'),
            'members' => array_map(static fn (Fields $member): array => [
                'player' => ['id' => $member->string('player_id'), 'handle' => $member->string('handle')],
                'role' => $member->string('role'),
            ], $this->members($row)),
            'created_at' => $row->time('created_at'),
        ];
    }
}
