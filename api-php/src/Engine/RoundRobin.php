<?php

declare(strict_types=1);

namespace App\Engine;

/** Poules (formats/round-robin.md). */
final class RoundRobin extends LeagueStage
{
    public const array POINTS = ['win' => 3, 'draw' => 1, 'loss' => 0, 'forfeit' => 0];
    public const array TIE_BREAKERS = ['points', 'head_to_head', 'game_diff', 'score_diff', 'wins'];
    public const array ALLOWED_TIE_BREAKERS = ['points', 'head_to_head', 'game_diff', 'score_diff', 'score_for', 'wins', 'losses'];
    private const int MAX_POOL_SIZE = 32;

    /** @var list<list<string>> */
    private array $pools = [];

    private bool $voidAll = false;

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
        $this->voidAll = 'void_all' === $this->config->string('on_withdrawal', 'forfeit_remaining');
    }

    protected function build(): void
    {
        if ([] !== $this->encounters) {
            throw new \LogicException('Les poules sont déjà générées.');
        }
        $groups = $this->config->int('groups', 1);
        EngineException::unless($groups >= 1, ErrorCode::InvalidConfig);
        EngineException::unless(\count($this->entries) >= 2 * $groups, ErrorCode::NotEnoughEntries);
        $pools = Seeding::serpentine($this->entries, $groups);
        $largest = max(array_map(\count(...), $pools ?: [[]]));
        EngineException::unless($largest <= self::MAX_POOL_SIZE && $this->bestOf >= 1, ErrorCode::InvalidConfig);
        $this->pools = $pools;

        foreach ($this->pools as $i => $pool) {
            $days = self::days($pool);
            if (2 === $this->config->int('legs', 1)) {
                foreach ($days as $day) {
                    $days[] = array_map(static fn (array $pair): array => [$pair[1], $pair[0]], $day);
                }
            }
            foreach ($days as $day => $pairs) {
                foreach ($pairs as $position => [$a, $b]) {
                    $this->add(new Encounter(
                        \sprintf('G%d-R%d-M%d', $i + 1, $day + 1, $position + 1),
                        GroupKind::Pool,
                        $i + 1,
                        $day + 1,
                        $position + 1,
                        $this->bestOf,
                        [new Slot(Source::entry(), $a), new Slot(Source::entry(), $b)],
                    ));
                }
            }
        }
    }

    /**
     * Méthode du cercle : le premier reste fixe, les autres tournent d'un cran par journée.
     *
     * @param list<string> $pool
     *
     * @return list<list<array{string, string}>>
     */
    private static function days(array $pool): array
    {
        $circle = 1 === \count($pool) % 2 ? [...$pool, Slot::EMPTY] : $pool;
        $size = \count($circle);
        $days = [];
        for ($day = 0; $day < $size - 1; ++$day) {
            $pairs = [];
            for ($i = 0; $i < intdiv($size, 2); ++$i) {
                $pair = [$circle[$i], $circle[$size - 1 - $i]];
                if (0 === $i && 1 === $day % 2) {
                    $pair = [$pair[1], $pair[0]];
                }
                if (!\in_array(Slot::EMPTY, $pair, true)) {
                    $pairs[] = $pair;
                }
            }
            $days[] = $pairs;
            $circle = [$circle[0], $circle[$size - 1], ...\array_slice($circle, 1, $size - 2)];
        }

        return $days;
    }

    private function isVoid(Encounter $encounter): bool
    {
        return $this->voidAll && array_any($encounter->slots, fn (Slot $slot): bool => isset($slot->entry, $this->withdrawn[$slot->entry]));
    }

    protected function counts(Encounter $encounter): bool
    {
        return parent::counts($encounter) && !$this->isVoid($encounter);
    }

    protected function refresh(): void
    {
        parent::refresh();
        foreach ($this->encounters as $encounter) {
            if ($this->isVoid($encounter) && !isset($this->results[$encounter->key])) {
                $encounter->reset(EncounterState::Cancelled);
            }
        }
    }

    public function standings(): array
    {
        $byPool = [];
        foreach ($this->encounters as $encounter) {
            $byPool[$encounter->number][] = $encounter;
        }
        $standings = [];
        foreach ($this->pools as $i => $pool) {
            $encounters = $byPool[$i + 1] ?? [];
            $tallies = $this->tally($pool, $encounters);
            $last = $this->voidAll ? array_values(array_filter($pool, fn (string $entry): bool => isset($this->withdrawn[$entry]))) : [];
            $ranked = $this->order(array_values(array_diff($pool, $last)), $encounters, $tallies);
            $rows = [];
            foreach ([...$ranked, ...$last] as $position => $entry) {
                $rows[] = new Row($position + 1, $entry, $tallies[$entry]->stats(), played: $tallies[$entry]->played);
            }
            $standings[] = new GroupStanding($i + 1, $rows);
        }

        return $standings;
    }

    public function snapshot(): Snapshot
    {
        $snapshot = parent::snapshot();

        return new Snapshot($snapshot->encounters, $snapshot->results, $snapshot->withdrawn, $this->pools);
    }

    public function restore(Snapshot $snapshot): void
    {
        $this->pools = $snapshot->pools;
        parent::restore($snapshot);
    }
}
