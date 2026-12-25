<?php

declare(strict_types=1);

namespace App\Command;

use App\Auth\Role;
use App\Db\Db;
use Symfony\Component\Console\Attribute\Argument;
use Symfony\Component\Console\Attribute\AsCommand;
use Symfony\Component\Console\Command\Command;
use Symfony\Component\Console\Style\SymfonyStyle;

#[AsCommand('app:grant-role', 'Donne un rôle global à un compte existant, par exemple au premier administrateur')]
final readonly class GrantRole
{
    public function __construct(private Db $db)
    {
    }

    public function __invoke(SymfonyStyle $io, #[Argument('Courriel du compte')] string $email, #[Argument('Rôle')] string $role = 'admin'): int
    {
        if (null === Role::tryFrom($role)) {
            $io->error('Rôles possibles : '.implode(', ', array_column(Role::cases(), 'value')));

            return Command::INVALID;
        }
        if (0 === $this->db->run('UPDATE accounts SET global_role = :role, updated_at = now() WHERE lower(email) = lower(:email)', ['role' => $role, 'email' => $email])) {
            $io->error('Aucun compte n\'a ce courriel.');

            return Command::FAILURE;
        }
        $io->success('Rôle attribué.');

        return Command::SUCCESS;
    }
}
