<?php

declare(strict_types=1);

namespace App\Engine;

enum ErrorCode: string
{
    case InvalidConfig = 'invalid-config';
    case NotEnoughEntries = 'not-enough-entries';
    case MatchNotReady = 'match-not-ready';
    case InvalidResult = 'invalid-result';
    case DrawNotAllowed = 'draw-not-allowed';
    case DownstreamStarted = 'downstream-started';
    case RoundNotComplete = 'round-not-complete';
    case StageComplete = 'stage-complete';
    case StageNotComplete = 'stage-not-complete';
}
