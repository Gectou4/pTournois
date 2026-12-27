<?php

declare(strict_types=1);

namespace App\Engine;

/** Cote Elo entière et symétrique (ADR 0006). */
final class Elo
{
    /**
     * Variation de la cote de A ; B reçoit l'opposé. L'ordre des opérations fait partie du contrat.
     *
     * @param 0|1|2 $halfPoints 2 : victoire de A, 1 : nul, 0 : défaite
     */
    public static function delta(int $ratingA, int $ratingB, int $halfPoints, int $kFactor = 32, int $maxDiff = 400): int
    {
        $diff = max(-$maxDiff, min($maxDiff, $ratingB - $ratingA));
        $expected = 1.0 / (1.0 + 10.0 ** ((float) $diff / 400.0));
        $raw = (float) $kFactor * ((float) $halfPoints / 2.0 - $expected);
        $rounded = (int) floor(abs($raw) + 0.5);

        return $raw < 0.0 ? -$rounded : $rounded;
    }
}
