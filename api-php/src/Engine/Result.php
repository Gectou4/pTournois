<?php

declare(strict_types=1);

namespace App\Engine;

/** Résultat saisi : soit les manches (une valeur par place, null = non classé), soit les places forfaites. */
final readonly class Result
{
    /**
     * @param list<list<int|null>>|null $games
     * @param list<int>                 $forfeits
     */
    private function __construct(public ?array $games, public array $forfeits)
    {
    }

    /** @param list<list<int|null>> $games */
    public static function played(array $games): self
    {
        return new self($games, []);
    }

    /** @param list<int> $slots numéros des places, à partir de 1 */
    public static function forfeit(array $slots): self
    {
        return new self(null, $slots);
    }
}
