<?php

declare(strict_types=1);

namespace App\Engine;

/**
 * Tout ce qu'il faut conserver pour retrouver une étape sans la régénérer : un arbre importé garde
 * ainsi ses propres liens, et un suisse ses appariements.
 */
final readonly class Snapshot
{
    /**
     * @param list<Encounter>             $encounters dans l'ordre de génération
     * @param array<string, Result>       $results    par clé de rencontre
     * @param array<string, list<string>> $withdrawn  par participant retiré, clés des rencontres déjà terminées à son retrait
     * @param list<list<string>>          $pools      composition des poules, par seed
     */
    public function __construct(
        public array $encounters,
        public array $results = [],
        public array $withdrawn = [],
        public array $pools = [],
    ) {
    }
}
