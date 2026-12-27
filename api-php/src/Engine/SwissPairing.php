<?php

declare(strict_types=1);

namespace App\Engine;

/**
 * Appariement suisse : le moins de revanches possible, puis le premier dans l'ordre des candidats (ADR 0005).
 *
 * Sur les `n` participants encore libres, le nombre minimal de revanches vaut `n / 2 - couplage maximal`
 * du graphe sans revanche. Ce test étant exact, chaque choix est définitif : aucun retour arrière.
 */
final class SwissPairing
{
    /** @var list<list<int>> adversaires jamais rencontrés */
    private array $fresh = [];

    /** @var array<int, true> */
    private array $free = [];

    /** @var array<int, int> partenaire dans le couplage courant, -1 si aucun */
    private array $mate = [];

    /** @param list<list<bool>> $met */
    private function __construct(private readonly array $met)
    {
        foreach ($met as $i => $line) {
            $this->fresh[] = array_keys(array_filter($line, static fn (bool $met, int $j): bool => !$met && $j !== $i, \ARRAY_FILTER_USE_BOTH));
            $this->free[$i] = true;
            $this->mate[$i] = -1;
        }
    }

    /**
     * @param list<string>                      $order     du mieux au moins bien classé
     * @param list<list<string>>                $packets   mêmes participants, en paquets pairs
     * @param array<string, array<string, int>> $opponents adversaires déjà rencontrés
     *
     * @return list<array{string, string}> le mieux classé d'abord
     */
    public static function pairs(array $order, array $packets, array $opponents): array
    {
        $flat = array_merge(...$packets);
        $met = array_map(
            static fn (string $a): array => array_map(static fn (string $b): bool => isset($opponents[$a][$b]), $flat),
            $flat,
        );
        $rank = array_flip($order);
        $pairs = [];
        foreach ((new self($met))->solve(array_map(\count(...), $packets)) as [$i, $j]) {
            [$a, $b] = [$flat[$i], $flat[$j]];
            $pairs[] = $rank[$a] < $rank[$b] ? [$a, $b] : [$b, $a];
        }

        return $pairs;
    }

    /**
     * @param list<int> $sizes effectif des paquets
     *
     * @return list<array{int, int}>
     */
    private function solve(array $sizes): array
    {
        $this->complete();
        $budget = $this->rematchesNeeded();
        $pairs = [];
        $start = 0;
        foreach ($sizes as $size) {
            $end = $start + $size;
            for ($first = $start; $first < $end; ++$first) {
                if (!isset($this->free[$first])) {
                    continue;
                }
                foreach ($this->candidates($first, $start, $end) as $other) {
                    $cost = $this->met[$first][$other] ? 1 : 0;
                    if ($cost <= $budget && $this->accept($first, $other, $budget - $cost)) {
                        $budget -= $cost;
                        $pairs[] = [$first, $other];
                        break;
                    }
                }
            }
            $start = $end;
        }

        return $pairs;
    }

    /** @return list<int> son paquet du dernier au premier, puis les suivants ; les revanches après tous les autres */
    private function candidates(int $first, int $start, int $end): array
    {
        $fresh = $rematches = [];
        $count = \count($this->met);
        for ($step = 0; $step < $count - $start; ++$step) {
            $other = $step < $end - $start ? $end - 1 - $step : $start + $step;
            if ($other === $first || !isset($this->free[$other])) {
                continue;
            }
            if ($this->met[$first][$other]) {
                $rematches[] = $other;
            } else {
                $fresh[] = $other;
            }
        }

        return [...$fresh, ...$rematches];
    }

    /** Retire la paire si les participants restants se complètent en `$budget` revanches au plus. */
    private function accept(int $first, int $other, int $budget): bool
    {
        [$free, $mate] = [$this->free, $this->mate];
        foreach ([$first, $other] as $vertex) {
            $partner = $this->mate[$vertex];
            if (-1 !== $partner) {
                $this->mate[$partner] = $this->mate[$vertex] = -1;
            }
        }
        unset($this->free[$first], $this->free[$other]);
        if ($this->rematchesNeeded() > $budget) {
            $this->complete();
        }
        if ($this->rematchesNeeded() <= $budget) {
            return true;
        }
        [$this->free, $this->mate] = [$free, $mate];

        return false;
    }

    private function rematchesNeeded(): int
    {
        $alone = 0;
        foreach ($this->free as $vertex => $_) {
            $alone += -1 === $this->mate[$vertex] ? 1 : 0;
        }

        return intdiv($alone, 2);
    }

    /** Rend le couplage maximal (algorithme d'Edmonds). */
    private function complete(): void
    {
        foreach ($this->free as $vertex => $_) {
            if (-1 === $this->mate[$vertex]) {
                $this->augment($vertex);
            }
        }
    }

    /** Cherche une chaîne augmentante depuis `$root`, en contractant les cycles impairs. */
    private function augment(int $root): void
    {
        $count = \count($this->met);
        $parent = array_fill(0, $count, -1);
        $base = range(0, $count - 1);
        $used = array_fill(0, $count, false);
        $used[$root] = true;
        $queue = [$root];

        for ($head = 0; $head < \count($queue); ++$head) {
            $v = $queue[$head];
            foreach ($this->fresh[$v] as $to) {
                if (!isset($this->free[$to]) || $base[$v] === $base[$to] || $this->mate[$v] === $to) {
                    continue;
                }
                if ($to === $root || (-1 !== $this->mate[$to] && -1 !== $parent[$this->mate[$to]])) {
                    $common = $this->commonBase($v, $to, $base, $parent);
                    $blossom = [];
                    foreach ([[$v, $to], [$to, $v]] as [$vertex, $child]) {
                        while ($base[$vertex] !== $common) {
                            $mate = $this->mate[$vertex];
                            $blossom[$base[$vertex]] = $blossom[$base[$mate]] = true;
                            $parent[$vertex] = $child;
                            $child = $mate;
                            $vertex = $parent[$mate];
                        }
                    }
                    for ($i = 0; $i < $count; ++$i) {
                        if (isset($blossom[$base[$i]])) {
                            $base[$i] = $common;
                            if (!$used[$i]) {
                                $used[$i] = true;
                                $queue[] = $i;
                            }
                        }
                    }
                } elseif (-1 === $parent[$to]) {
                    $parent[$to] = $v;
                    if (-1 === $this->mate[$to]) {
                        while (-1 !== $to) {
                            $previous = $parent[$to];
                            $next = $this->mate[$previous];
                            $this->mate[$to] = $previous;
                            $this->mate[$previous] = $to;
                            $to = $next;
                        }

                        return;
                    }
                    $used[$this->mate[$to]] = true;
                    $queue[] = $this->mate[$to];
                }
            }
        }
    }

    /**
     * @param array<int, int> $base
     * @param array<int, int> $parent
     */
    private function commonBase(int $a, int $b, array $base, array $parent): int
    {
        $seen = [];
        while (true) {
            $a = $base[$a];
            $seen[$a] = true;
            if (-1 === $this->mate[$a]) {
                break;
            }
            $a = $parent[$this->mate[$a]];
        }
        while (!isset($seen[$base[$b]])) {
            $b = $parent[$this->mate[$base[$b]]];
        }

        return $base[$b];
    }
}
