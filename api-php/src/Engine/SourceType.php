<?php

declare(strict_types=1);

namespace App\Engine;

enum SourceType: string
{
    case Seed = 'seed';
    case Winner = 'winner';
    case Loser = 'loser';
    case Entry = 'entry';
    case Empty = 'empty';
}
