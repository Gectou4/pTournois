<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Auth\Role;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Problem;

/** Droits sur un tournoi (domain.md, § 7.2). Un tournoi invisible est traité comme absent. */
final readonly class Access
{
    public const array OWNER = ['owner'];
    public const array ORGANIZER = ['owner', 'organizer'];
    public const array REFEREE = ['owner', 'organizer', 'referee'];

    public function __construct(private Db $db, private Deadlines $deadlines)
    {
    }

    public function read(Call $call, string $tournament): Fields
    {
        $row = $this->visible($call, $tournament);
        $this->deadlines->apply($tournament);

        return $row;
    }

    /** Verrouille le tournoi jusqu'à la fin de la transaction, sans exiger de rôle. */
    public function lock(Call $call, string $tournament): Fields
    {
        $call->me();
        // Deux requêtes : le rôle lu avec le verrou daterait d'avant l'attente.
        $this->db->one('SELECT 1 FROM tournaments WHERE id = :id FOR UPDATE', ['id' => $tournament]);
        $row = $this->visible($call, $tournament);
        $this->deadlines->apply($tournament);

        return $row;
    }

    /**
     * Verrouille le tournoi pour qui a l'un de ces rôles.
     *
     * @param list<string> $roles
     */
    public function write(Call $call, string $tournament, array $roles): Fields
    {
        $row = $this->lock($call, $tournament);

        return self::has($call, $row, $roles) ? $row : throw Problem::forbidden();
    }

    /**
     * @param Fields       $tournament ligne rendue par `read`, `lock` ou `write`
     * @param list<string> $roles
     */
    public static function has(Call $call, Fields $tournament, array $roles): bool
    {
        return true === $call->identity?->is(Role::TournamentAdmin) || \in_array($tournament->optionalString('my_role'), $roles, true);
    }

    /** Tournoi d'une étape, d'une rencontre, d'un participant ou d'un défi. */
    public function tournamentOf(string $table, string $id): string
    {
        $sql = match ($table) {
            'stages', 'entries' => "SELECT tournament_id FROM $table WHERE id = :id",
            'matches', 'challenges' => "SELECT s.tournament_id FROM $table x JOIN stages s ON s.id = x.stage_id WHERE x.id = :id",
            default => throw new \LogicException('Table inattendue.'),
        };

        return $this->db->one($sql, ['id' => $id])?->string('tournament_id') ?? throw Problem::notFound();
    }

    public static function requireRunning(Fields $tournament): void
    {
        if ('in_progress' !== $tournament->string('state')) {
            throw Problem::conflict('tournament-locked', 'Le tournoi n\'est pas en cours.');
        }
    }

    private function visible(Call $call, string $tournament): Fields
    {
        $row = $this->db->one(
            'SELECT t.*, s.role AS my_role FROM tournaments t
             LEFT JOIN tournament_staff s ON s.tournament_id = t.id AND s.account_id = CAST(:me AS uuid)
             WHERE t.id = :id',
            ['id' => $tournament, 'me' => $call->identity?->account],
        );
        $hidden = 'draft' === $row?->string('state')
            && null === $row->optionalString('my_role')
            && true !== $call->identity?->is(Role::TournamentAdmin);

        return null === $row || $hidden ? throw Problem::notFound() : $row;
    }
}
