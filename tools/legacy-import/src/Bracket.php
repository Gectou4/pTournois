<?php

declare(strict_types=1);

/**
 * Traduit la numérotation legacy (type, finale, numero) en clés et en sources explicites.
 * Formules : include/functions.inc.php, calcul_finales() du legacy, lues à l'envers.
 */
final readonly class Bracket
{
    public int $rounds;
    public ?int $losersFrom;
    private int $firstLosers;

    /** $winner et $looser : nombre de matchs du premier tour et du premier tour repêché. */
    public function __construct(int $winner, public bool $double, int $looser)
    {
        if (!self::powerOfTwo($winner) || ($double && (!self::powerOfTwo($looser) || $looser < 2 || $looser > $winner))) {
            throw new DomainException("taille d'arbre invalide (winner=$winner, looser=$looser)");
        }
        $this->rounds = self::log2($winner) + 1;
        $this->losersFrom = $double ? $this->rounds - self::log2($looser) : null;
        $this->firstLosers = intdiv($looser, 2);
    }

    private static function powerOfTwo(int $n): bool
    {
        return $n > 0 && ($n & ($n - 1)) === 0;
    }

    private static function log2(int $n): int
    {
        return strlen(decbin($n)) - 1;
    }

    /** @return array{string, int, int}|null [préfixe, tour, position] ; null si hors de l'arbre */
    public function locate(string $type, int $finale, int $numero): ?array
    {
        if ($type === 'W' && $finale === 0) {
            return $this->double && $numero === 1 ? ['F', 1, 1] : null;
        }
        if (!self::powerOfTwo($finale) || $numero < 1) {
            return null;
        }
        if ($type === 'W') {
            $round = $this->rounds - self::log2($finale);
            return $round >= 1 && $numero <= $finale ? ['W', $round, $numero] : null;
        }
        if ($type !== 'L' || !$this->double || $finale > $this->firstLosers || $numero > 2 * $finale) {
            return null;
        }
        $second = $numero > $finale;
        $round = 2 * self::log2(intdiv($this->firstLosers, $finale)) + 1 + (int) $second;
        return ['L', $round, $second ? $numero - $finale : $numero];
    }

    /** @return list<array{string, string}|null> source de chaque place : [winner|loser, clé] ; null au premier tour */
    public function sources(string $prefix, int $round, int $position): array
    {
        $winner = fn(string $p, int $r, int $m): array => ['winner', "$p-R$r-M$m"];
        $loser = fn(int $r, int $m): array => ['loser', "W-R$r-M$m"];
        if ($prefix === 'F') {
            return [$winner('W', $this->rounds, 1), $winner('L', 2 * ($this->rounds - (int) $this->losersFrom), 1)];
        }
        if ($prefix === 'W') {
            return $round === 1 ? [null, null] : [$winner('W', $round - 1, 2 * $position - 1), $winner('W', $round - 1, 2 * $position)];
        }
        if ($round === 1) {
            $pair = $this->firstLosers + 1 - $position;    // croisement du premier tour repêché
            return [$loser((int) $this->losersFrom, 2 * $pair), $loser((int) $this->losersFrom, 2 * $pair - 1)];
        }
        if ($round % 2 === 0) {
            return [$loser((int) $this->losersFrom + intdiv($round, 2), $position), $winner('L', $round - 1, $position)];
        }
        return [$winner('L', $round - 1, 2 * $position - 1), $winner('L', $round - 1, 2 * $position)];
    }
}
