<?php

declare(strict_types=1);

namespace App\Engine;

/** Classement par critères successifs (formats/README.md, § 4). */
final class Ranking
{
    /**
     * @param list<string>                                              $entries
     * @param list<string>                                              $criteria
     * @param array<string, array<string, int|list<int>>>               $values     plus grand = meilleur ; `seed` obligatoire, plus petit = meilleur
     * @param (\Closure(list<string>): (array<string, int>|null))|null  $headToHead null si des membres du bloc ne se sont pas rencontrés
     *
     * @return list<string>
     */
    public static function order(array $entries, array $criteria, array $values, ?\Closure $headToHead = null): array
    {
        if (\count($entries) < 2) {
            return $entries;
        }
        if ([] === $criteria) {
            usort($entries, static fn (string $a, string $b): int => $values[$a]['seed'] <=> $values[$b]['seed']);

            return $entries;
        }

        $rest = \array_slice($criteria, 1);
        $isHeadToHead = 'head_to_head' === $criteria[0];
        if ($isHeadToHead) {
            $current = null === $headToHead ? null : $headToHead($entries);
            if (null === $current) {
                return self::order($entries, $rest, $values, $headToHead);
            }
        } else {
            $current = [];
            foreach ($entries as $entry) {
                $current[$entry] = $values[$entry][$criteria[0]];
            }
        }

        usort($entries, static fn (string $a, string $b): int => $current[$b] <=> $current[$a]);
        $blocks = [];
        $block = -1;
        $previous = null;
        foreach ($entries as $entry) {
            if (null === $previous || $current[$entry] !== $current[$previous]) {
                ++$block;
            }
            $blocks[$block][] = $entry;
            $previous = $entry;
        }

        // La confrontation directe se recalcule dans chaque sous-bloc tant qu'elle sépare.
        $following = $isHeadToHead && \count($blocks) > 1 ? $criteria : $rest;

        return array_merge(...array_map(
            static fn (array $block): array => self::order($block, $following, $values, $headToHead),
            $blocks,
        ));
    }
}
