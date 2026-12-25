<?php

declare(strict_types=1);

namespace App\Engine;

/** Étape en duels où tout le monde marque des points : poules et suisse. */
abstract class LeagueStage extends Stage
{
    protected PointsScale $points;

    /** @var list<string> */
    protected array $tieBreakers;

    abstract protected function defaultPoints(): PointsScale;

    /** @return list<string> */
    abstract protected function defaultTieBreakers(): array;

    /** @return list<string> */
    abstract protected function allowedTieBreakers(): array;

    protected function configure(): void
    {
        $this->points = PointsScale::fromOptions($this->config->child('points'), $this->defaultPoints());
        $this->tieBreakers = $this->config->has('tie_breakers') ? $this->config->strings('tie_breakers') : $this->defaultTieBreakers();
        EngineException::unless([] === array_diff($this->tieBreakers, $this->allowedTieBreakers()), ErrorCode::InvalidConfig);
    }

    protected function counts(Encounter $encounter): bool
    {
        return EncounterState::Completed === $encounter->state;
    }

    /**
     * @param list<string>    $entries
     * @param list<Encounter> $encounters
     *
     * @return array<string, Tally>
     */
    protected function tally(array $entries, array $encounters): array
    {
        $tallies = [];
        foreach ($entries as $entry) {
            $tallies[$entry] = new Tally();
        }
        foreach ($encounters as $encounter) {
            if (!$this->counts($encounter)) {
                continue;
            }
            [$a, $b] = $this->pair($encounter);
            foreach ([[0, $a->entry], [1, $b->entry]] as [$i, $entry]) {
                if (null === $entry || !isset($tallies[$entry])) {
                    continue;
                }
                $tally = $tallies[$entry];
                if (Outcome::Bye === $encounter->outcome) {
                    ++$tally->wins;
                    $tally->points += $this->points->win;
                    continue;
                }
                ++$tally->played;
                $tally->gameDiff += $encounter->gameDiff[$i];
                $tally->scoreDiff += $encounter->totals[$i] - $encounter->totals[1 - $i];
                $tally->scoreFor += $encounter->totals[$i];
                if ($encounter->winner === $entry) {
                    ++$tally->wins;
                    $tally->points += $this->points->win;
                } elseif (null === $encounter->winner) {
                    ++$tally->draws;
                    $tally->points += $this->points->draw;
                } else {
                    ++$tally->losses;
                    $tally->points += Outcome::Played === $encounter->outcome ? $this->points->loss : $this->points->forfeit;
                }
            }
        }

        return $tallies;
    }

    /**
     * @param list<string>         $entries
     * @param list<Encounter>      $encounters
     * @param array<string, Tally> $tallies
     *
     * @return list<string>
     */
    protected function order(array $entries, array $encounters, array $tallies): array
    {
        $values = [];
        foreach ($entries as $entry) {
            $values[$entry] = $tallies[$entry]->criteria($this->seeds[$entry]);
        }

        return Ranking::order($entries, $this->tieBreakers, $values, function (array $block) use ($encounters): ?array {
            /** @var list<string> $block */
            $members = array_fill_keys($block, true);
            $inside = $pairs = [];
            foreach ($encounters as $encounter) {
                [$a, $b] = $this->pair($encounter);
                if ($this->counts($encounter) && isset($a->entry, $b->entry, $members[$a->entry], $members[$b->entry])) {
                    $inside[] = $encounter;
                    $pairs[min($a->entry, $b->entry).' '.max($a->entry, $b->entry)] = true;
                }
            }
            if (\count($pairs) < intdiv(\count($block) * (\count($block) - 1), 2)) {
                return null;
            }

            return array_map(static fn (Tally $tally): int => $tally->points, $this->tally($block, $inside));
        });
    }
}
