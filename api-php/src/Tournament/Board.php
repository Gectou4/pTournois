<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Engine\StageEngine;
use App\Engine\StageType;
use App\Fields;

/** Étape chargée : son moteur et les lignes lues, pour n'écrire ensuite que les différences. */
final readonly class Board
{
    /**
     * @param array<string, Fields> $matches par clé
     * @param array<string, string> $status  par participant, tel qu'enregistré
     */
    public function __construct(
        public Fields $stage,
        public StageType $type,
        public StageEngine $engine,
        public array $matches,
        public array $status,
    ) {
    }
}
