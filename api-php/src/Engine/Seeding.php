<?php

declare(strict_types=1);

namespace App\Engine;

final class Seeding
{
    /** @return list<int> ordre des seeds au premier tour d'un arbre de `$size` places */
    public static function bracketOrder(int $size): array
    {
        $order = [1];
        while (\count($order) < $size) {
            $total = 2 * \count($order) + 1;
            $next = [];
            foreach ($order as $seed) {
                array_push($next, $seed, $total - $seed);
            }
            $order = $next;
        }

        return $order;
    }

    /** Plus petite puissance de 2 supérieure ou égale à `$count`, et au moins `$minimum`. */
    public static function bracketSize(int $count, int $minimum = 1): int
    {
        $size = $minimum;
        while ($size < $count) {
            $size *= 2;
        }

        return $size;
    }

    /**
     * @template T
     *
     * @param list<T> $items
     *
     * @return list<list<T>>
     */
    public static function serpentine(array $items, int $groups): array
    {
        $result = array_fill(0, max(0, $groups), []);
        foreach ($items as $i => $item) {
            $column = $i % $groups;
            $result[0 === intdiv($i, $groups) % 2 ? $column : $groups - 1 - $column][] = $item;
        }

        return $result;
    }

    /**
     * Évite au premier tour les rencontres entre membres d'un même groupe (formats/README.md, § 6).
     *
     * @param list<Seeded> $seeds
     *
     * @return list<Seeded>
     */
    public static function separateGroups(array $seeds): array
    {
        $count = \count($seeds);
        $size = self::bracketSize($count);
        $order = self::bracketOrder($size);
        $opponent = [];
        foreach ($order as $i => $seed) {
            $opponent[$seed] = $order[$i ^ 1] ?? $seed;
        }
        $conflict = static function (array $seeds, int $seed) use ($opponent): bool {
            /** @var array<int, Seeded> $seeds */
            $a = $seeds[$seed - 1] ?? null;
            $b = $seeds[$opponent[$seed] - 1] ?? null;

            return null !== $a && null !== $b && $a->group === $b->group;
        };

        for ($top = 1; $top <= intdiv($size, 2); ++$top) {
            if (!$conflict($seeds, $top)) {
                continue;
            }
            $low = $opponent[$top];
            $others = array_values(array_filter(
                range(1, $count),
                static fn (int $seed): bool => $seed !== $low && $seeds[$seed - 1]->rank === $seeds[$low - 1]->rank,
            ));
            usort($others, static fn (int $a, int $b): int => [abs($a - $low), -$a] <=> [abs($b - $low), -$b]);
            foreach ($others as $other) {
                $trial = $seeds;
                [$trial[$low - 1], $trial[$other - 1]] = [$seeds[$other - 1], $seeds[$low - 1]];
                if (!$conflict($trial, $low) && !$conflict($trial, $other)) {
                    $seeds = array_values($trial);
                    break;
                }
            }
        }

        return $seeds;
    }
}
