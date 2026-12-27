<?php

declare(strict_types=1);

namespace App\Engine;

final readonly class Ruleset
{
    public function __construct(
        public Decision $decision,
        public ResultUnit $unit,
        public int $bestOf,
    ) {
    }
}
