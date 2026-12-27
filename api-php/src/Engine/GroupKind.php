<?php

declare(strict_types=1);

namespace App\Engine;

enum GroupKind: string
{
    case Pool = 'pool';
    case Winners = 'winners';
    case Losers = 'losers';
    case Final = 'final';
    case ThirdPlace = 'third_place';
    case Swiss = 'swiss';
    case Ffa = 'ffa';
    case Ladder = 'ladder';

    public function isBracket(): bool
    {
        return match ($this) {
            self::Winners, self::Losers, self::Final, self::ThirdPlace => true,
            default => false,
        };
    }
}
