<?php

declare(strict_types=1);

namespace App\Engine;

final class Slot
{
    /** Occupant d'une place définitivement vide. `null` : occupant encore inconnu. */
    public const string EMPTY = '';

    public ?int $score = null;

    /** Place dans un heat terminé. */
    public ?int $rank = null;

    public function __construct(
        public readonly Source $source,
        public ?string $entry = null,
    ) {
    }

    public function isEmpty(): bool
    {
        return self::EMPTY === $this->entry;
    }
}
