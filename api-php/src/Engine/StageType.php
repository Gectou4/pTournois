<?php

declare(strict_types=1);

namespace App\Engine;

enum StageType: string
{
    case RoundRobin = 'round_robin';
    case SingleElimination = 'single_elimination';
    case DoubleElimination = 'double_elimination';
    case Swiss = 'swiss';
    case FfaPoints = 'ffa_points';
    case Ladder = 'ladder';
}
