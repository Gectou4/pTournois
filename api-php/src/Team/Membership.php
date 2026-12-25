<?php

declare(strict_types=1);

namespace App\Team;

use App\Auth\Identity;
use App\Auth\Role;
use App\Db\Db;

/** Droits sur une équipe (domain.md, § 7.3). */
final readonly class Membership
{
    public function __construct(private Db $db)
    {
    }

    public function owns(?Identity $identity, string $team): bool
    {
        return null !== $identity?->player && null !== $this->db->one(
            'SELECT 1 FROM teams WHERE id = :team AND owner_player_id = CAST(:player AS uuid) AND archived_at IS NULL',
            ['team' => $team, 'player' => $identity->player],
        );
    }

    /** Propriétaire ou capitaine : gère les membres, inscrit l'équipe et déclare ses scores. */
    public function leads(?Identity $identity, string $team): bool
    {
        return $this->owns($identity, $team) || (null !== $identity?->player && null !== $this->db->one(
            "SELECT 1 FROM team_members m JOIN teams t ON t.id = m.team_id
             WHERE m.team_id = :team AND m.player_id = CAST(:player AS uuid) AND m.role = 'captain' AND m.active AND t.archived_at IS NULL",
            ['team' => $team, 'player' => $identity->player],
        ));
    }

    public static function moderates(?Identity $identity): bool
    {
        return true === $identity?->is(Role::CommunityManager);
    }
}
