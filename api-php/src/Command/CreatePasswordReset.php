<?php

declare(strict_types=1);

namespace App\Command;

use App\Auth\PasswordReset;
use Symfony\Component\Console\Attribute\Argument;
use Symfony\Component\Console\Attribute\AsCommand;
use Symfony\Component\Console\Command\Command;
use Symfony\Component\Console\Style\SymfonyStyle;

#[AsCommand('app:password-reset', 'Crée un code à usage unique pour choisir un nouveau mot de passe')]
final readonly class CreatePasswordReset
{
    public function __construct(private PasswordReset $resets)
    {
    }

    public function __invoke(SymfonyStyle $io, #[Argument('Courriel du compte')] string $email): int
    {
        $secret = $this->resets->create($email);
        if (null === $secret) {
            $io->error('Aucun compte actif n\'a ce courriel.');

            return Command::FAILURE;
        }
        $io->writeln($secret);

        return Command::SUCCESS;
    }
}
