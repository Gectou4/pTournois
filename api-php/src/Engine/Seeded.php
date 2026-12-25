<?php

declare(strict_types=1);

namespace App\Engine;

/** Qualifié, avec son groupe d'origine et son rang dans ce groupe. */
final readonly class Seeded
{
    public function __construct(public int $group, public int $rank, public string $entry)
    {
    }
}
