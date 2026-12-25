<?php

declare(strict_types=1);

namespace App\Engine;

/** Rencontre terminée d'un ladder. */
final readonly class Duel
{
    public function __construct(
        public string $entryA,
        public string $entryB,
        public Result $result,
        public \DateTimeImmutable $completedAt,
    ) {
    }
}
