<?php

declare(strict_types=1);

namespace App\Engine;

/** États connus du moteur. `live`, `reported` et `disputed` relèvent de l'application. */
enum EncounterState: string
{
    case Pending = 'pending';
    case Ready = 'ready';
    case Completed = 'completed';
    case Cancelled = 'cancelled';

    public function isOver(): bool
    {
        return self::Completed === $this || self::Cancelled === $this;
    }
}
