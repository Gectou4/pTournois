<?php

declare(strict_types=1);

namespace App\Engine;

/** Système suisse (formats/swiss.md). */
final class Swiss extends LeagueStage
{
    public const array POINTS = ['win' => 2, 'draw' => 1, 'loss' => 0, 'forfeit' => 0];
    public const array TIE_BREAKERS = ['points', 'losses', 'buchholz', 'head_to_head', 'game_diff', 'score_diff'];
    public const array ALLOWED_TIE_BREAKERS = ['points', 'losses', 'buchholz', 'head_to_head', 'game_diff', 'score_diff', 'score_for', 'wins'];
    private const int MINIMUM = 4;
    private const int MAXIMUM = 256;

    private ?int $winsToAdvance = null;
    private ?int $lossesToEliminate = null;
    private int $totalRounds = 0;

    protected function defaultPoints(): PointsScale
    {
        return new PointsScale(...self::POINTS);
    }

    protected function defaultTieBreakers(): array
    {
        return self::TIE_BREAKERS;
    }

    protected function allowedTieBreakers(): array
    {
        return self::ALLOWED_TIE_BREAKERS;
    }

    protected function configure(): void
    {
        parent::configure();
        $count = \count($this->entries);
        $this->winsToAdvance = $this->config->optionalInt('wins_to_advance');
        $this->lossesToEliminate = $this->config->optionalInt('losses_to_eliminate');
        self::checkThresholds($this->config);
        EngineException::unless($count >= self::MINIMUM, ErrorCode::NotEnoughEntries);
        EngineException::unless($count <= self::MAXIMUM, ErrorCode::InvalidConfig);

        $default = 0;
        while (1 << $default < $count) {
            ++$default;
        }
        $this->totalRounds = $this->config->int('rounds', $default);
        EngineException::unless(
            $this->hasThresholds() || ($this->totalRounds >= 1 && $this->totalRounds <= intdiv($count + 1, 2)),
            ErrorCode::InvalidConfig,
        );
    }

    public static function checkThresholds(Options $config): void
    {
        $wins = $config->optionalInt('wins_to_advance');
        $losses = $config->optionalInt('losses_to_eliminate');
        EngineException::unless((null === $wins) === (null === $losses), ErrorCode::InvalidConfig);
        EngineException::unless(($wins ?? 1) >= 1 && ($losses ?? 1) >= 1, ErrorCode::InvalidConfig);
    }

    private function hasThresholds(): bool
    {
        return null !== $this->winsToAdvance;
    }

    protected function drawAllowed(): bool
    {
        return !$this->hasThresholds();
    }

    private function round(): int
    {
        return array_last($this->encounters)->round ?? 0;
    }

    private function roundDone(): bool
    {
        return array_all($this->encounters, static fn (Encounter $encounter): bool => EncounterState::Completed === $encounter->state);
    }

    /** @return array<string, array<string, int>> nombre de rencontres jouées contre chaque adversaire */
    private function opponents(): array
    {
        $opponents = array_fill_keys($this->entries, []);
        foreach ($this->encounters as $encounter) {
            $present = $encounter->present();
            if (EncounterState::Completed === $encounter->state && 2 === \count($present)) {
                [$a, $b] = $present;
                $opponents[$a][$b] = ($opponents[$a][$b] ?? 0) + 1;
                $opponents[$b][$a] = ($opponents[$b][$a] ?? 0) + 1;
            }
        }

        return $opponents;
    }

    /** @return array<string, Tally> */
    private function tallies(): array
    {
        $tallies = $this->tally($this->entries, $this->encounters());
        foreach ($this->opponents() as $entry => $opponents) {
            foreach ($opponents as $opponent => $times) {
                $tallies[$entry]->buchholz += $times * $tallies[$opponent]->points;
            }
        }

        return $tallies;
    }

    private function status(string $entry, Tally $tally): EntryStatus
    {
        return match (true) {
            isset($this->withdrawn[$entry]) => EntryStatus::Withdrawn,
            null !== $this->winsToAdvance && $tally->wins >= $this->winsToAdvance => EntryStatus::Advanced,
            null !== $this->lossesToEliminate && $tally->losses >= $this->lossesToEliminate => EntryStatus::Eliminated,
            default => EntryStatus::Active,
        };
    }

    /**
     * @param array<string, Tally> $tallies
     *
     * @return list<string>
     */
    private function running(array $tallies): array
    {
        return array_values(array_filter($this->entries, fn (string $entry): bool => EntryStatus::Active === $this->status($entry, $tallies[$entry])));
    }

    public function isComplete(): bool
    {
        if (0 === $this->round() || !$this->roundDone()) {
            return false;
        }

        return (!$this->hasThresholds() && $this->round() >= $this->totalRounds) || [] === $this->running($this->tallies());
    }

    /** Un résultat n'est plus corrigeable quand il a servi à apparier le tour suivant (domain.md, § 5.5). */
    protected function checkCorrection(Encounter $encounter): void
    {
        EngineException::unless($encounter->round === $this->round(), ErrorCode::DownstreamStarted);
    }

    protected function build(): void
    {
        EngineException::unless($this->roundDone(), ErrorCode::RoundNotComplete);
        EngineException::unless(!$this->isComplete(), ErrorCode::StageComplete);
        $tallies = $this->tallies();
        $order = $this->running($tallies);
        usort($order, fn (string $a, string $b): int => [-$tallies[$a]->points, $tallies[$a]->losses, -$tallies[$a]->buchholz, $this->seeds[$a]]
            <=> [-$tallies[$b]->points, $tallies[$b]->losses, -$tallies[$b]->buchholz, $this->seeds[$b]]);

        $bye = null;
        if ([] !== $order && 1 === \count($order) % 2) {
            $bye = $this->exempted($order);
            $order = array_values(array_diff($order, [$bye]));
        }
        $round = $this->round() + 1;
        $pairs = 1 === $round ? $this->firstRound($order) : SwissPairing::pairs($order, self::packets($order, $tallies), $this->opponents());
        if (null !== $bye) {
            $pairs[] = [$bye, Slot::EMPTY];
        }

        foreach ($pairs as $i => $pair) {
            $bestOf = $this->bestOfFor($pair, $tallies);
            EngineException::unless(1 === $bestOf % 2 || $this->drawAllowed(), ErrorCode::InvalidConfig);
            $this->add(new Encounter(\sprintf('S-R%d-M%d', $round, $i + 1), GroupKind::Swiss, 1, $round, $i + 1, $bestOf, array_map(
                static fn (string $entry): Slot => new Slot(Slot::EMPTY === $entry ? Source::empty() : Source::entry(), $entry),
                $pair,
            )));
        }
    }

    /** @param non-empty-list<string> $order dernier parmi ceux qui ont reçu le moins de byes */
    private function exempted(array $order): string
    {
        $byes = array_fill_keys($order, 0);
        foreach ($this->encounters as $encounter) {
            if (Outcome::Bye === $encounter->outcome && isset($encounter->winner, $byes[$encounter->winner])) {
                ++$byes[$encounter->winner];
            }
        }
        $fewest = min($byes);

        return array_find(array_reverse($order), static fn (string $entry): bool => $byes[$entry] === $fewest) ?? $order[0];
    }

    /**
     * @param list<string> $order
     *
     * @return list<array{string, string}>
     */
    private function firstRound(array $order): array
    {
        $count = \count($order);
        $half = intdiv($count, 2);
        $fold = 'fold' === $this->config->string('first_round', 'slide');
        $pairs = [];
        for ($i = 0; $i < $half; ++$i) {
            $pairs[] = [$order[$i], $order[$fold ? $count - 1 - $i : $i + $half]];
        }

        return $pairs;
    }

    /**
     * Groupe par bilan ; le dernier d'un paquet impair passe en tête du suivant.
     *
     * @param list<string>         $order
     * @param array<string, Tally> $tallies
     *
     * @return list<list<string>>
     */
    private static function packets(array $order, array $tallies): array
    {
        $packets = [];
        foreach ($order as $entry) {
            $packets[$tallies[$entry]->points.' '.$tallies[$entry]->losses][] = $entry;
        }
        $even = [];
        $carried = [];
        foreach ($packets as $packet) {
            $packet = [...$carried, ...$packet];
            $carried = 1 === \count($packet) % 2 ? array_splice($packet, -1) : [];
            if ([] !== $packet) {
                $even[] = $packet;
            }
        }

        return $even;
    }

    /**
     * @param array{string, string} $pair
     * @param array<string, Tally>  $tallies
     */
    private function bestOfFor(array $pair, array $tallies): int
    {
        $decisive = $this->hasThresholds() && array_any($pair, fn (string $entry): bool => isset($tallies[$entry])
            && ($tallies[$entry]->wins === $this->winsToAdvance - 1 || $tallies[$entry]->losses === $this->lossesToEliminate - 1));

        return $decisive ? $this->config->int('best_of_decisive', $this->bestOf) : $this->bestOf;
    }

    public function standings(): array
    {
        $tallies = $this->tallies();
        $advanced = $others = [];
        foreach ($this->entries as $entry) {
            if (EntryStatus::Advanced === $this->status($entry, $tallies[$entry])) {
                $advanced[] = $entry;
            } else {
                $others[] = $entry;
            }
        }
        $encounters = $this->encounters();
        $rows = [];
        foreach ([...$this->order($advanced, $encounters, $tallies), ...$this->order($others, $encounters, $tallies)] as $i => $entry) {
            $tally = $tallies[$entry];
            $rows[] = new Row(
                $i + 1,
                $entry,
                $tally->stats() + ['buchholz' => $tally->buchholz],
                status: $this->status($entry, $tally),
                played: $tally->played,
            );
        }

        return [new GroupStanding(1, $rows)];
    }

    public function qualifiers(QualificationRule $rule): array
    {
        if (!$rule->allAdvanced) {
            return parent::qualifiers($rule);
        }
        EngineException::unless($this->hasThresholds(), ErrorCode::InvalidConfig);
        EngineException::unless($this->isComplete(), ErrorCode::StageNotComplete);
        $advanced = array_filter($this->standings()[0]->rows, static fn (Row $row): bool => EntryStatus::Advanced === $row->status);

        return array_map(static fn (Row $row): string => $row->entry, array_values($advanced));
    }
}
