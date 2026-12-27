<?php

declare(strict_types=1);

namespace App\Engine;

enum EntryStatus: string
{
    case Active = 'active';
    case Advanced = 'advanced';
    case Eliminated = 'eliminated';
    case Withdrawn = 'withdrawn';
}
