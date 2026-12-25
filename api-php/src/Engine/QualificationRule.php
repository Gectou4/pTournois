<?php

declare(strict_types=1);

namespace App\Engine;

final readonly class QualificationRule
{
    public function __construct(
        public int $perGroup = 0,
        public int $bestNext = 0,
        public bool $avoidSameGroup = false,
        public bool $allAdvanced = false,
    ) {
        EngineException::unless($perGroup >= 0 && $bestNext >= 0, ErrorCode::InvalidConfig);
    }

    /** @param array<array-key, mixed> $rule */
    public static function fromArray(array $rule): self
    {
        $options = new Options($rule);

        return new self(
            $options->int('per_group', 0),
            $options->int('best_next', 0),
            $options->bool('avoid_same_group'),
            $options->bool('all_advanced'),
        );
    }

    /**
     * Applique la règle à des groupes déjà classés et sans participant retiré.
     *
     * @param array<int, list<Row>> $groups par numéro de groupe
     * @param list<string>          $ratios statistiques comparées par match joué
     *
     * @return list<string>
     */
    public function select(array $groups, array $ratios): array
    {
        EngineException::unless($this->bestNext <= \count($groups), ErrorCode::InvalidConfig);
        $chosen = [];
        for ($rank = 1; $rank <= $this->perGroup; ++$rank) {
            array_push($chosen, ...self::level($groups, $rank, $ratios));
        }
        array_push($chosen, ...\array_slice(self::level($groups, $this->perGroup + 1, $ratios), 0, $this->bestNext));
        if ($this->avoidSameGroup) {
            $chosen = Seeding::separateGroups($chosen);
        }

        return array_map(static fn (Seeded $seeded): string => $seeded->entry, $chosen);
    }

    /**
     * @param array<int, list<Row>> $groups
     * @param list<string>          $ratios
     *
     * @return list<Seeded>
     */
    private static function level(array $groups, int $rank, array $ratios): array
    {
        $rows = [];
        foreach ($groups as $group => $lines) {
            if (isset($lines[$rank - 1])) {
                $rows[$group] = $lines[$rank - 1];
            }
        }
        $numbers = array_keys($rows);
        usort($numbers, static function (int $a, int $b) use ($rows, $ratios): int {
            foreach ($ratios as $ratio) {
                $order = Row::compareRatio($rows[$b], $rows[$a], $ratio);
                if (0 !== $order) {
                    return $order;
                }
            }

            return $a <=> $b;
        });

        return array_map(static fn (int $group): Seeded => new Seeded($group, $rank, $rows[$group]->entry), $numbers);
    }
}
