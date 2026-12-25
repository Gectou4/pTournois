<?php

declare(strict_types=1);

namespace App\Engine;

/**
 * Contrat commun des formats à rencontres (formats/README.md, § 1). Pur : ni base, ni horloge, ni hasard.
 * Le ladder, qui dépend de dates et n'a pas de rencontres à générer, a sa propre classe.
 */
interface StageEngine
{
    /** @return list<Encounter> rencontres créées : toutes, ou celles du tour suivant */
    public function generate(): array;

    /** @return list<Encounter> toutes les rencontres modifiées, dans l'ordre de génération */
    public function record(string $key, Result $result): array;

    /** @return list<Encounter> toutes les rencontres modifiées, dans l'ordre de génération */
    public function withdraw(string $entry): array;

    /**
     * Efface le résultat enregistré d'une rencontre, aux mêmes conditions qu'une correction.
     *
     * @return list<Encounter> toutes les rencontres modifiées
     */
    public function reopen(string $key): array;

    /**
     * Annule un retrait : ses forfaits disparaissent, aux mêmes conditions qu'une correction.
     *
     * @return list<Encounter> toutes les rencontres modifiées
     */
    public function reinstate(string $entry): array;

    /** @return list<string> clés des rencontres alimentées, même indirectement, par celle-ci */
    public function dependents(string $key): array;

    /** @return list<GroupStanding> */
    public function standings(): array;

    public function isComplete(): bool;

    /** @return list<string> */
    public function qualifiers(QualificationRule $rule): array;

    /** @return list<Encounter> */
    public function encounters(): array;

    public function snapshot(): Snapshot;

    public function restore(Snapshot $snapshot): void;
}
