<?php

declare(strict_types=1);

namespace App\Engine;

/** Manches FFA à points (formats/ffa-points.md). */
final class FfaPoints extends Stage
{
    private const int MAXIMUM = 256;
    public const array TIE_BREAKERS = ['points', 'countback', 'last_game'];

    /** @var list<Options> */
    private array $rounds = [];

    /** @var list<int> */
    private array $pointsTable = [];

    /** @var list<string> */
    private array $tieBreakers = [];

    /** @var array<string, list<Row>> classement de chaque heat, recalculé à chaque changement */
    private array $heatRows = [];

    protected function configure(): void
    {
        $this->rounds = $this->config->children('rounds');
        $this->pointsTable = $this->config->ints('points_table');
        $this->tieBreakers = $this->config->has('tie_breakers') ? $this->config->strings('tie_breakers') : self::TIE_BREAKERS;
        EngineException::unless(\count($this->entries) >= 2, ErrorCode::NotEnoughEntries);
        EngineException::unless(\count($this->entries) <= self::MAXIMUM, ErrorCode::InvalidConfig);
        self::check($this->config);
    }

    /** Contrôles qui ne dépendent pas de l'effectif. */
    public static function check(Options $config): void
    {
        $rounds = $config->children('rounds');
        $table = $config->ints('points_table');
        EngineException::unless([] !== $rounds, ErrorCode::InvalidConfig);
        EngineException::unless(!$config->has('tie_breakers') || [] === array_diff($config->strings('tie_breakers'), self::TIE_BREAKERS), ErrorCode::InvalidConfig);
        foreach ($table as $i => $points) {
            EngineException::unless(0 === $i || $points <= $table[$i - 1], ErrorCode::InvalidConfig);
        }
        foreach ($rounds as $i => $round) {
            $last = $i === \count($rounds) - 1;
            $size = $round->int('heat_size', $config->int('heat_size', 0));
            $advance = $round->optionalInt('advance_per_heat');
            EngineException::unless($round->int('games', 1) >= 1 && ($advance ?? 1) >= 1, ErrorCode::InvalidConfig);
            EngineException::unless($size >= 2 && $last === (null === $advance), ErrorCode::InvalidConfig);
            EngineException::unless($last ? 0 === $round->int('best_next', 0) : $advance < $size, ErrorCode::InvalidConfig);
        }
    }

    private function heatSize(Options $round): int
    {
        return $round->int('heat_size', $this->config->int('heat_size', 0));
    }

    private function round(): int
    {
        return array_last($this->encounters)->round ?? 0;
    }

    private function roundDone(): bool
    {
        return array_all($this->encounters, static fn (Encounter $encounter): bool => EncounterState::Completed === $encounter->state);
    }

    public function isComplete(): bool
    {
        return $this->round() > 0 && $this->roundDone() && ($this->round() === \count($this->rounds) || [] === $this->nextEntries());
    }

    /** @return list<string> qualifiés du tour en cours */
    private function nextEntries(): array
    {
        $round = $this->rounds[$this->round() - 1];
        $groups = [];
        foreach ($this->encounters as $heat) {
            if ($heat->round === $this->round()) {
                $groups[$heat->position] = $this->withoutWithdrawn($this->heatRows[$heat->key]);
            }
        }

        return new QualificationRule($round->int('advance_per_heat', 0), $round->int('best_next', 0))->select($groups, ['points', 'wins']);
    }

    protected function build(): void
    {
        EngineException::unless($this->roundDone(), ErrorCode::RoundNotComplete);
        EngineException::unless(!$this->isComplete(), ErrorCode::StageComplete);
        $entries = 0 === $this->round()
            ? array_values(array_filter($this->entries, fn (string $entry): bool => !isset($this->withdrawn[$entry])))
            : $this->nextEntries();
        $number = $this->round() + 1;
        $round = $this->rounds[$number - 1];
        $size = $this->heatSize($round);
        foreach (Seeding::serpentine($entries, intdiv(\count($entries) + $size - 1, $size)) as $i => $heat) {
            if ([] === $heat) {
                continue;
            }
            $this->add(new Encounter(\sprintf('H-R%d-M%d', $number, $i + 1), GroupKind::Ffa, $i + 1, $number, $i + 1, $round->int('games', 1), array_map(
                static fn (string $entry): Slot => new Slot(Source::entry(), $entry),
                $heat,
            )));
        }
    }

    protected function checkResult(Encounter $encounter, Result $result): void
    {
        $games = $result->games ?? [];
        $complete = array_all($games, static fn (array $game): bool => \count($game) === \count($encounter->slots));
        EngineException::unless(\count($games) === $encounter->bestOf && $complete, ErrorCode::InvalidResult);
    }

    protected function checkCorrection(Encounter $encounter): void
    {
        EngineException::unless($encounter->round === $this->round(), ErrorCode::DownstreamStarted);
    }

    protected function refresh(): void
    {
        $this->heatRows = [];
        $carry = $this->config->bool('carry_points');
        $carried = [];
        // Les heats viennent par tour : les points d'un tour sont connus avant ceux du suivant.
        foreach ($this->encounters as $heat) {
            $rows = $this->heatRows[$heat->key] = $this->rankHeat($heat, $carry ? $carried : []);
            foreach ($rows as $row) {
                $carried[$row->entry] = $row->stats['points'];
            }
            $done = isset($this->results[$heat->key]);
            $heat->reset($done ? EncounterState::Completed : EncounterState::Ready);
            if ($done) {
                $byEntry = array_column($rows, null, 'entry');
                $heat->outcome = Outcome::Played;
                $heat->winner = $rows[0]->entry;
                foreach ($heat->slots as $slot) {
                    $row = $byEntry[$slot->entry ?? ''] ?? null;
                    $slot->score = $row?->stats['points'];
                    $slot->rank = $row?->rank;
                }
            }
        }
    }

    /**
     * @param array<string, int> $carried points reportés du tour précédent
     *
     * @return non-empty-list<Row>
     */
    private function rankHeat(Encounter $heat, array $carried): array
    {
        $entries = $heat->present();
        $count = \count($entries);
        $points = $wins = $values = [];
        $places = array_fill_keys($entries, array_fill(0, $count, 0));
        $last = array_fill_keys($entries, 0);
        foreach ($entries as $entry) {
            $points[$entry] = $carried[$entry] ?? 0;
        }
        foreach ($this->results[$heat->key]->games ?? [] as $game) {
            // Un participant retiré avant la fin du heat est non classé partout.
            foreach ($entries as $i => $entry) {
                $game[$i] = $this->isGone($entry, $heat) ? null : $game[$i] ?? null;
            }
            foreach ($entries as $i => $entry) {
                $value = $game[$i];
                if (null === $value) {
                    $last[$entry] = $count + 1;
                    continue;
                }
                $better = \count(array_filter($game, fn (?int $other): bool => null !== $other
                    && ($this->ruleset->unit->lowestWins() ? $other < $value : $other > $value)));
                $points[$entry] += $this->pointsTable[$better] ?? 0;
                ++$places[$entry][$better];
                $last[$entry] = $better + 1;
            }
        }
        foreach ($entries as $i => $entry) {
            $wins[$entry] = $places[$entry][0] ?? 0;
            $values[$entry] = [
                'points' => $points[$entry],
                'countback' => array_values($places[$entry]),
                'last_game' => -$last[$entry],
                'seed' => $i,
            ];
        }
        $rows = [];
        foreach (Ranking::order($entries, $this->tieBreakers, $values) as $i => $entry) {
            $rows[] = new Row($i + 1, $entry, ['points' => $points[$entry], 'wins' => $wins[$entry]], played: $heat->bestOf);
        }
        if ([] === $rows) {
            throw new \LogicException(\sprintf('Le heat %s est vide.', $heat->key));
        }

        return $rows;
    }

    public function standings(): array
    {
        $rows = [];
        foreach ($this->encounters as $heat) {
            if (EncounterState::Completed === $heat->state || 1 === $heat->round) {
                // Le tour le plus avancé remplace les précédents.
                foreach ($this->heatRows[$heat->key] as $row) {
                    $rows[$row->entry] = [$heat->round, $row];
                }
            }
        }
        uasort($rows, function (array $a, array $b): int {
            /** @var array{int, Row} $a */
            /** @var array{int, Row} $b */
            $order = [$b[0], $a[1]->rank] <=> [$a[0], $b[1]->rank];
            $order = 0 !== $order ? $order : Row::compareRatio($b[1], $a[1], 'points');

            return 0 !== $order ? $order : $this->seeds[$a[1]->entry] <=> $this->seeds[$b[1]->entry];
        });
        $lines = [];
        foreach (array_values($rows) as $i => [$round, $row]) {
            $lines[] = new Row($i + 1, $row->entry, ['round' => $round, 'heat_rank' => $row->rank] + $row->stats, played: $row->played);
        }

        return [new GroupStanding(1, $lines)];
    }

    public function qualifiers(QualificationRule $rule): array
    {
        EngineException::unless($this->isComplete(), ErrorCode::StageNotComplete);
        EngineException::unless(0 === $rule->bestNext, ErrorCode::InvalidConfig);
        $rows = \array_slice($this->withoutWithdrawn($this->standings()[0]->rows), 0, $rule->perGroup);

        return array_map(static fn (Row $row): string => $row->entry, $rows);
    }
}
