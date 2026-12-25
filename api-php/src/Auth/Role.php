<?php

declare(strict_types=1);

namespace App\Auth;

/** Rôle global (domain.md, § 7.1). */
enum Role: string
{
    case Admin = 'admin';
    case TournamentAdmin = 'tournament_admin';
    case CommunityManager = 'community_manager';
}
