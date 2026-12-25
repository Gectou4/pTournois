<?php

declare(strict_types=1);

namespace App\Engine;

/** Base des arbres. Chaque place suit sa source explicite (ADR 0002). */
abstract class Elimination extends Stage
{
    protected const bool DRAW_ALLOWED = false;

    /** Nombre de tours de l'arbre complet, même s'il est arrêté avant la finale. */
    protected int $rounds = 0;

    abstract protected function minimumEntries(): int;

    abstract protected function maximumEntries(): int;

    abstract protected function minimumSize(): int;

    /** Rencontres créées après l'arbre principal. */
    abstract protected function buildRest(int $size): void;

    abstract protected function isFinal(Encounter $encounter): bool;

    /** Palier de sortie du perdant ; plus grand = éliminé plus tard. Null : pas éliminé. */
    abstract protected function exitLevel(Encounter $encounter): ?int;

    protected function stopAt(): int
    {
        return $this->config->int('stop_at', 1);
    }

    protected function build(): void
    {
        if ([] !== $this->encounters) {
            throw new \LogicException('L\'arbre est déjà généré.');
        }
        $count = \count($this->entries);
        EngineException::unless($count >= $this->minimumEntries(), ErrorCode::NotEnoughEntries);
        EngineException::unless($count <= $this->maximumEntries(), ErrorCode::InvalidConfig);
        $size = Seeding::bracketSize($count, $this->minimumSize());
        $stop = $this->stopAt();
        EngineException::unless($stop >= 1 && $stop < $size && $stop === Seeding::bracketSize($stop), ErrorCode::InvalidConfig);

        $this->rounds = self::log2($size);
        $order = Seeding::bracketOrder($size);
        for ($round = 1; $round <= $this->rounds - self::log2($stop); ++$round) {
            for ($position = 1; $position <= $size >> $round; ++$position) {
                $this->addDuel('W', GroupKind::Winners, $round, $position, $this->rounds, 1 === $round
                    ? [Source::seed($order[2 * $position - 2]), Source::seed($order[2 * $position - 1])]
                    : [
                        Source::winner(\sprintf('W-R%d-M%d', $round - 1, 2 * $position - 1)),
                        Source::winner(\sprintf('W-R%d-M%d', $round - 1, 2 * $position)),
                    ]);
            }
        }
        $this->buildRest($size);
    }

    /** @param array{Source, Source} $sources */
    protected function addDuel(string $prefix, GroupKind $kind, int $round, int $position, int $lastRound, array $sources): void
    {
        $bestOf = $this->bestOfFor($kind, $lastRound - $round + 1);
        EngineException::unless(1 === $bestOf % 2 || Decision::Games !== $this->ruleset->decision, ErrorCode::InvalidConfig);
        $this->add(new Encounter(
            \sprintf('%s-R%d-M%d', $prefix, $round, $position),
            $kind,
            1,
            $round,
            $position,
            $bestOf,
            [new Slot($sources[0]), new Slot($sources[1])],
        ));
    }

    private function bestOfFor(GroupKind $kind, int $roundsFromEnd): int
    {
        foreach ($this->config->children('best_of_overrides') as $override) {
            if ($override->string('bracket', '') === $kind->value && $override->int('rounds_from_end', $roundsFromEnd) === $roundsFromEnd) {
                return $override->int('best_of', $this->bestOf);
            }
        }

        return $this->bestOf;
    }

    protected function refresh(): void
    {
        // Les rencontres sont créées après leurs sources : un seul passage suffit.
        foreach ($this->encounters as $encounter) {
            foreach ($encounter->slots as $slot) {
                $slot->entry = match ($slot->source->type) {
                    SourceType::Seed => $this->entries[($slot->source->seed ?? 0) - 1] ?? Slot::EMPTY,
                    SourceType::Winner => $this->source($slot)->winner,
                    SourceType::Loser => $this->source($slot)->loser,
                    SourceType::Entry, SourceType::Empty => $slot->entry,
                };
            }
            $this->settle($encounter);
        }
    }

    private function source(Slot $slot): Encounter
    {
        return $this->encounters[$slot->source->match ?? ''] ?? throw new \LogicException('Source inconnue.');
    }

    /** Refus si un résultat a été enregistré dans une rencontre qui dépend de celle-ci. */
    protected function checkCorrection(Encounter $encounter): void
    {
        foreach ($this->dependents($encounter->key) as $key) {
            EngineException::unless(!isset($this->results[$key]), ErrorCode::DownstreamStarted);
        }
    }

    public function dependents(string $key): array
    {
        $reached = [$key => true];
        $dependents = [];
        foreach ($this->encounters as $other) {
            if (array_any($other->slots, static fn (Slot $slot): bool => isset($slot->source->match, $reached[$slot->source->match]))) {
                $reached[$other->key] = true;
                $dependents[] = $other->key;
            }
        }

        return $dependents;
    }

    /** @return list<list<string>> participants par palier, du meilleur au moins bon */
    private function tiers(): array
    {
        $out = [];
        foreach ($this->encounters as $encounter) {
            if (EncounterState::Completed !== $encounter->state) {
                continue;
            }
            $double = Outcome::DoubleForfeit === $encounter->outcome;
            $losers = $double ? $encounter->present() : array_filter([$encounter->loser ?? Slot::EMPTY], static fn (string $entry): bool => Slot::EMPTY !== $entry);
            // Le dernier chiffre sépare le vainqueur et le perdant de la petite finale.
            $level = $this->exitLevel($encounter);
            if (GroupKind::ThirdPlace === $encounter->kind) {
                $level = 10 * ($this->rounds - 1);
                if (!$double) {
                    if (null !== $encounter->winner) {
                        $out[$encounter->winner] = $level + 2;
                    }
                    ++$level;
                }
            } elseif (null !== $level) {
                $level *= 10;
            }
            if (null !== $level) {
                foreach ($losers as $entry) {
                    $out[$entry] = $level;
                }
            }
        }

        $tiers = [];
        foreach ($this->entries as $entry) {
            $tiers[$out[$entry] ?? \PHP_INT_MAX][] = $entry;
        }
        krsort($tiers);

        return array_values($tiers);
    }

    public function standings(): array
    {
        $finalWithoutWinner = $this->isComplete() && array_any(
            $this->encounters,
            fn (Encounter $encounter): bool => $this->isFinal($encounter) && Outcome::DoubleForfeit === $encounter->outcome,
        );
        $rows = [];
        foreach ($this->tiers() as $i => $tier) {
            $start = \count($rows) + 1;
            $placement = 0 === $i && $finalWithoutWinner ? [2, 2] : [$start, $start + \count($tier) - 1];
            foreach ($tier as $offset => $entry) {
                $rows[] = new Row($start + $offset, $entry, placement: $placement);
            }
        }

        return [new GroupStanding(1, $rows)];
    }

    /** Un nombre qui coupe un palier est refusé, et un participant retiré n'est pas remplacé. */
    public function qualifiers(QualificationRule $rule): array
    {
        EngineException::unless($this->isComplete(), ErrorCode::StageNotComplete);
        $total = 0;
        foreach ($this->tiers() as $tier) {
            $total += \count($tier);
            if ($total >= $rule->perGroup) {
                break;
            }
        }
        EngineException::unless($total === $rule->perGroup, ErrorCode::InvalidConfig);
        $rows = \array_slice($this->standings()[0]->rows, 0, $rule->perGroup);

        return array_map(static fn (Row $row): string => $row->entry, $this->withoutWithdrawn($rows));
    }

    public function restore(Snapshot $snapshot): void
    {
        $last = 0;
        foreach ($snapshot->encounters as $encounter) {
            if (GroupKind::Winners === $encounter->kind) {
                $last = max($last, $encounter->round);
            }
        }
        $this->rounds = $last + self::log2($this->stopAt());
        parent::restore(new Snapshot(self::sourcesFirst($snapshot->encounters), $snapshot->results, $snapshot->withdrawn));
    }

    /**
     * Place chaque rencontre après celles qui l'alimentent, sans changer l'ordre reçu quand il convient.
     *
     * @param list<Encounter> $encounters
     *
     * @return list<Encounter>
     */
    private static function sourcesFirst(array $encounters): array
    {
        $byKey = array_column($encounters, null, 'key');
        $sorted = $visiting = [];
        $visit = static function (string $key) use (&$visit, &$sorted, &$visiting, $byKey): void {
            if (isset($sorted[$key])) {
                return;
            }
            if (!isset($byKey[$key]) || isset($visiting[$key])) {
                throw new \LogicException(\sprintf('Source inconnue ou cyclique : %s.', $key));
            }
            $visiting[$key] = true;
            foreach ($byKey[$key]->slots as $slot) {
                if (null !== $slot->source->match) {
                    $visit($slot->source->match);
                }
            }
            $sorted[$key] = $byKey[$key];
        };
        foreach ($encounters as $encounter) {
            $visit($encounter->key);
        }

        return array_values($sorted);
    }

    private static function log2(int $power): int
    {
        for ($log = 0; $power > 1; $power >>= 1) {
            ++$log;
        }

        return $log;
    }
}
