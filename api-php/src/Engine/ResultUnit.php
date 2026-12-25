<?php

declare(strict_types=1);

namespace App\Engine;

enum ResultUnit: string
{
    case Score = 'score';
    case Time = 'time';
    case Placement = 'placement';

    public function lowestWins(): bool
    {
        return self::Score !== $this;
    }
}
