<?php

declare(strict_types=1);

namespace App\Auth;

/** Auteur d'une requête. */
final readonly class Identity
{
    /** @param string|null $session session du cookie, absente avec un jeton */
    public function __construct(
        public string $account,
        public ?string $player,
        public ?Role $role,
        public bool $canWrite,
        public ?string $session,
    ) {
    }

    /** `admin` a tous les rôles. */
    public function is(Role ...$roles): bool
    {
        return Role::Admin === $this->role || \in_array($this->role, $roles, true);
    }
}
