<?php

declare(strict_types=1);

namespace App\Engine;

final readonly class LadderStanding
{
    /**
     * @param list<LadderRow> $rows     classement affiché
     * @param list<LadderRow> $inactive participants inactifs ou retirés, dans l'ordre des cotes
     */
    public function __construct(public array $rows, public array $inactive)
    {
    }
}
