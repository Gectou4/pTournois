<?php

declare(strict_types=1);

namespace App\Engine;

enum Decision: string
{
    case Games = 'games';
    case Aggregate = 'aggregate';
    case GamesThenAggregate = 'games_then_aggregate';
}
