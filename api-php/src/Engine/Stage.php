<?php

declare(strict_types=1);

namespace App\Engine;

/** État d'une étape : ses rencontres, le journal des résultats et les retraits. */
abstract class Stage implements StageEngine
{
    protected const bool DRAW_ALLOWED = true;

    /** @var array<string, Encounter> dans l'ordre de génération, sources avant dépendances */
    protected array $encounters = [];

    /** @var array<string, Result> */
    protected array $results = [];

    /** @var array<string, array<string, true>> rencontres déjà terminées au moment du retrait */
    protected array $withdrawn = [];

    /** @var array<string, int> */
    protected readonly array $seeds;

    protected readonly int $bestOf;

    /** @param list<string> $entries participants, par seed */
    public function __construct(
        protected readonly Options $config,
        protected readonly array $entries,
        protected readonly Ruleset $ruleset,
    ) {
        $seeds = [];
        foreach ($entries as $i => $entry) {
            $seeds[$entry] = $i + 1;
        }
        if (\count($seeds) !== \count($entries) || isset($seeds[Slot::EMPTY])) {
            throw new \InvalidArgumentException('Chaque participant doit être unique et non vide.');
        }
        $this->seeds = $seeds;
        $this->bestOf = $config->int('best_of', $ruleset->bestOf);
        $this->configure();
    }

    /** Contrôle la configuration avant toute génération. */
    protected function configure(): void
    {
    }

    /** Crée les rencontres dans `$this->encounters`. */
    abstract protected function build(): void;

    /** @return array<int, list<Row>> lignes par groupe, sans les participants retirés */
    protected function qualifiableGroups(): array
    {
        $groups = [];
        foreach ($this->standings() as $standing) {
            $groups[$standing->group] = $this->withoutWithdrawn($standing->rows);
        }

        return $groups;
    }

    /**
     * @param list<Row> $rows
     *
     * @return list<Row>
     */
    protected function withoutWithdrawn(array $rows): array
    {
        return array_values(array_filter($rows, fn (Row $row): bool => !isset($this->withdrawn[$row->entry])));
    }

    public function generate(): array
    {
        $known = $this->encounters;
        $this->attempt(function (): void {
            $this->build();
            $this->refresh();
        });

        return array_values(array_diff_key($this->encounters, $known));
    }

    public function record(string $key, Result $result): array
    {
        return $this->attempt(function () use ($key, $result): void {
            $encounter = $this->encounters[$key] ?? null;
            $corrects = isset($this->results[$key]);
            EngineException::unless(
                null !== $encounter && ($corrects || EncounterState::Ready === $encounter->state),
                ErrorCode::MatchNotReady,
            );
            $this->checkResult($encounter, $result);
            if ($corrects) {
                $this->checkCorrection($encounter);
            }
            $this->results[$key] = $result;
            $this->refresh();
        });
    }

    public function withdraw(string $entry): array
    {
        return $this->attempt(function () use ($entry): void {
            EngineException::unless(isset($this->seeds[$entry]) && !isset($this->withdrawn[$entry]), ErrorCode::InvalidResult);
            $over = array_filter($this->encounters, static fn (Encounter $encounter): bool => $encounter->state->isOver());
            $this->withdrawn[$entry] = array_map(static fn (): true => true, $over);
            $this->refresh();
        });
    }

    public function reopen(string $key): array
    {
        return $this->attempt(function () use ($key): void {
            $encounter = $this->encounters[$key] ?? null;
            EngineException::unless(null !== $encounter && isset($this->results[$key]), ErrorCode::MatchNotReady);
            $this->checkCorrection($encounter);
            unset($this->results[$key]);
            // Une rencontre rouverte n'est plus acquise pour qui s'est retiré depuis.
            foreach (array_keys($this->withdrawn) as $entry) {
                unset($this->withdrawn[$entry][$key]);
            }
            $this->refresh();
        });
    }

    public function reinstate(string $entry): array
    {
        return $this->attempt(function () use ($entry): void {
            EngineException::unless(isset($this->withdrawn[$entry]), ErrorCode::InvalidResult);
            foreach ($this->encounters as $encounter) {
                if ($encounter->state->isOver() && $encounter->involves($entry) && $this->isGone($entry, $encounter)) {
                    $this->checkCorrection($encounter);
                }
            }
            unset($this->withdrawn[$entry]);
            $this->refresh();
        });
    }

    public function dependents(string $key): array
    {
        return [];
    }

    public function isComplete(): bool
    {
        return [] !== $this->encounters
            && array_all($this->encounters, static fn (Encounter $encounter): bool => $encounter->state->isOver());
    }

    public function qualifiers(QualificationRule $rule): array
    {
        EngineException::unless($this->isComplete(), ErrorCode::StageNotComplete);

        return $rule->select($this->qualifiableGroups(), ['points', 'game_diff', 'score_diff']);
    }

    public function encounters(): array
    {
        return array_values($this->encounters);
    }

    public function snapshot(): Snapshot
    {
        return new Snapshot(
            array_map(static fn (Encounter $encounter): Encounter => $encounter->blueprint(), $this->encounters()),
            $this->results,
            array_map(static fn (array $keys): array => array_keys($keys), $this->withdrawn),
        );
    }

    public function restore(Snapshot $snapshot): void
    {
        $this->attempt(function () use ($snapshot): void {
            $this->encounters = [];
            foreach ($snapshot->encounters as $encounter) {
                foreach ($encounter->slots as $slot) {
                    if ($slot->source->isDirect() && !$slot->isEmpty() && !isset($this->seeds[$slot->entry ?? ''])) {
                        throw new \LogicException(\sprintf('La rencontre %s désigne un participant étranger à l\'étape.', $encounter->key));
                    }
                }
                $this->encounters[$encounter->key] = $encounter->blueprint();
            }
            $this->results = $snapshot->results;
            $this->withdrawn = array_map(static fn (array $keys): array => array_fill_keys($keys, true), $snapshot->withdrawn);
            $this->refresh();
        });
    }

    protected function add(Encounter $encounter): void
    {
        EngineException::unless($encounter->bestOf >= 1, ErrorCode::InvalidConfig);
        $this->encounters[$encounter->key] = $encounter;
    }

    protected function checkResult(Encounter $encounter, Result $result): void
    {
        Score::of($this->ruleset, $encounter->bestOf, $result, $this->drawAllowed());
    }

    protected function checkCorrection(Encounter $encounter): void
    {
    }

    protected function drawAllowed(): bool
    {
        return static::DRAW_ALLOWED;
    }

    /** Recalcule toutes les rencontres à partir du journal. */
    protected function refresh(): void
    {
        foreach ($this->encounters as $encounter) {
            $this->settle($encounter);
        }
    }

    /** Le participant s'est retiré avant la fin de cette rencontre. */
    protected function isGone(?string $entry, Encounter $encounter): bool
    {
        return null !== $entry && isset($this->withdrawn[$entry]) && !isset($this->withdrawn[$entry][$encounter->key]);
    }

    /** Calcule l'état d'un duel à partir de ses places, des retraits et du journal. */
    protected function settle(Encounter $encounter): void
    {
        $encounter->reset(EncounterState::Pending);
        [$slotA, $slotB] = $this->pair($encounter);
        $a = $slotA->entry;
        $b = $slotB->entry;
        if (null === $a || null === $b) {
            return;
        }
        if ($slotA->isEmpty() && $slotB->isEmpty()) {
            $encounter->state = EncounterState::Cancelled;
            $encounter->winner = $encounter->loser = Slot::EMPTY;

            return;
        }
        if ($slotA->isEmpty() || $slotB->isEmpty()) {
            $present = $slotA->isEmpty() ? $b : $a;
            $gone = $this->isGone($present, $encounter);
            $encounter->state = EncounterState::Completed;
            $encounter->outcome = $gone ? Outcome::DoubleForfeit : Outcome::Bye;
            $encounter->winner = $gone ? Slot::EMPTY : $present;
            $encounter->loser = Slot::EMPTY;

            return;
        }

        $result = $this->results[$encounter->key] ?? $this->withdrawalForfeit($encounter, $a, $b);
        if (null === $result) {
            $encounter->state = EncounterState::Ready;

            return;
        }
        $score = Score::of($this->ruleset, $encounter->bestOf, $result, $this->drawAllowed());
        $encounter->state = EncounterState::Completed;
        $encounter->outcome = $score->outcome;
        $encounter->gameDiff = $score->gameDiff;
        $encounter->totals = $score->totals;
        [$slotA->score, $slotB->score] = $score->score;
        if (null !== $score->winner) {
            [$encounter->winner, $encounter->loser] = 0 === $score->winner ? [$a, $b] : [$b, $a];
        } elseif (Outcome::DoubleForfeit === $score->outcome) {
            $encounter->winner = $encounter->loser = Slot::EMPTY;
        }
    }

    private function withdrawalForfeit(Encounter $encounter, string $a, string $b): ?Result
    {
        $slots = array_keys(array_filter([1 => $this->isGone($a, $encounter), 2 => $this->isGone($b, $encounter)]));

        return [] === $slots ? null : Result::forfeit($slots);
    }

    /** @return array{Slot, Slot} */
    protected function pair(Encounter $encounter): array
    {
        $a = $encounter->slots[0];
        $b = $encounter->slots[1] ?? null;
        if (null === $b || 2 !== \count($encounter->slots)) {
            throw new \LogicException(\sprintf('La rencontre %s n\'est pas un duel.', $encounter->key));
        }

        return [$a, $b];
    }

    /**
     * Applique un changement en entier ou pas du tout.
     *
     * @param \Closure(): void $change
     *
     * @return list<Encounter> rencontres modifiées
     */
    private function attempt(\Closure $change): array
    {
        $encounters = array_map(static fn (Encounter $encounter): Encounter => clone $encounter, $this->encounters);
        $results = $this->results;
        $withdrawn = $this->withdrawn;
        try {
            $change();
        } catch (\Throwable $error) {
            $this->encounters = $encounters;
            $this->results = $results;
            $this->withdrawn = $withdrawn;
            throw $error;
        }

        return array_values(array_filter(
            $this->encounters,
            static fn (Encounter $encounter): bool => ($encounters[$encounter->key] ?? null)?->toArray() !== $encounter->toArray(),
        ));
    }
}
