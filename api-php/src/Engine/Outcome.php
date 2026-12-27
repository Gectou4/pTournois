<?php

declare(strict_types=1);

namespace App\Engine;

enum Outcome: string
{
    case Played = 'played';
    case Forfeit = 'forfeit';
    case DoubleForfeit = 'double_forfeit';
    case Bye = 'bye';
}
