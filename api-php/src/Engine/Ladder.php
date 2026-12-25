<?php

declare(strict_types=1);

namespace App\Engine;

/** Classement permanent (formats/ladder.md). Les cotes viennent du rejeu des rencontres, dans l'ordre de validation. */
final class Ladder
{
    /** @var array<string, int> */
    private readonly array $seeds;

    private bool $closed = false;

    /**
     * @param list<string>       $entries        par ordre d'inscription
     * @param array<string, int> $initialRatings cotes de départ propres à un participant (import)
     * @param array<string, Duel|null> $duels    rencontres déjà jouées, par clé et dans l'ordre ; null : annulée, sa position est conservée
     */
    public function __construct(
        private readonly Options $config,
        private readonly array $entries,
        private readonly Ruleset $ruleset,
        private readonly array $initialRatings = [],
        private array $duels = [],
    ) {
        $this->seeds = array_flip($entries);
        EngineException::unless('elo' === $config->string('rating_system', 'elo'), ErrorCode::InvalidConfig);
        EngineException::unless(($config->limit('inactivity_days', 30) ?? 1) >= 1, ErrorCode::InvalidConfig);
    }

    /**
     * Ajoute une rencontre à la suite, ou corrige celle de même clé à sa position d'origine.
     *
     * @return array<string, LadderRow> cotes de tous les participants
     */
    public function record(string $key, ?Duel $duel): array
    {
        EngineException::unless(!$this->closed, ErrorCode::StageComplete);
        if (null !== $duel) {
            EngineException::unless(
                $duel->entryA !== $duel->entryB && isset($this->seeds[$duel->entryA], $this->seeds[$duel->entryB]),
                ErrorCode::InvalidResult,
            );
        }
        $duels = $this->duels;
        $duels[$key] = $duel;
        $ratings = $this->replay($duels);
        $this->duels = $duels;

        return $ratings;
    }

    /** @return array<string, LadderRow> */
    public function ratings(): array
    {
        return $this->replay($this->duels);
    }

    public function close(): void
    {
        $this->closed = true;
    }

    public function isComplete(): bool
    {
        return $this->closed;
    }

    /**
     * @param array<string, Duel|null> $duels
     *
     * @return array<string, LadderRow>
     */
    private function replay(array $duels): array
    {
        $default = $this->config->int('initial_rating', 1000);
        $kFactor = $this->config->int('k_factor', 32);
        $maxDiff = $this->config->int('max_diff', 400);
        $rows = [];
        foreach ($this->entries as $entry) {
            $rows[$entry] = new LadderRow($entry, $this->initialRatings[$entry] ?? $default);
        }
        foreach ($duels as $duel) {
            if (null === $duel) {
                continue;
            }
            $score = Score::of($this->ruleset, $this->ruleset->bestOf, $duel->result, true);
            $a = $rows[$duel->entryA];
            $b = $rows[$duel->entryB];
            foreach ([$a, $b] as $row) {
                $row->lastPlayedAt = max($row->lastPlayedAt ?? $duel->completedAt, $duel->completedAt);
            }
            if (Outcome::DoubleForfeit === $score->outcome) {
                continue;
            }
            $halfPoints = match ($score->winner) {
                0 => 2,
                1 => 0,
                null => 1,
            };
            $delta = Elo::delta($a->rating, $b->rating, $halfPoints, $kFactor, $maxDiff);
            $a->rating += $delta;
            $b->rating -= $delta;
            if (1 === $halfPoints) {
                ++$a->draws;
                ++$b->draws;
            } else {
                [$winner, $loser] = 2 === $halfPoints ? [$a, $b] : [$b, $a];
                ++$winner->wins;
                ++$loser->losses;
            }
        }

        return $rows;
    }

    /**
     * @param array<string, \DateTimeImmutable> $joinedAt
     * @param list<string>                      $withdrawn
     */
    public function standings(\DateTimeImmutable $asOf, array $joinedAt, array $withdrawn = []): LadderStanding
    {
        $days = $this->config->limit('inactivity_days', 30);
        $rows = array_values($this->ratings());
        usort($rows, fn (LadderRow $a, LadderRow $b): int => [$b->rating, $b->wins, $a->losses, $this->seeds[$a->entry]]
            <=> [$a->rating, $a->wins, $b->losses, $this->seeds[$b->entry]]);
        $active = $inactive = [];
        foreach ($rows as $row) {
            $since = $row->lastPlayedAt ?? $joinedAt[$row->entry] ?? throw new \InvalidArgumentException('Date d\'inscription manquante.');
            $idle = null !== $days && $since->add(new \DateInterval(\sprintf('PT%dS', $days * 86400))) <= $asOf;
            if ($idle || \in_array($row->entry, $withdrawn, true)) {
                $inactive[] = $row;
            } else {
                $active[] = $row;
            }
        }

        return new LadderStanding($active, $inactive);
    }

    /**
     * @param array<string, \DateTimeImmutable> $joinedAt
     * @param list<string>                      $withdrawn
     *
     * @return list<string> les premiers participants actifs, après clôture
     */
    public function qualifiers(QualificationRule $rule, \DateTimeImmutable $asOf, array $joinedAt, array $withdrawn = []): array
    {
        EngineException::unless($this->closed, ErrorCode::StageNotComplete);
        $rows = \array_slice($this->standings($asOf, $joinedAt, $withdrawn)->rows, 0, $rule->perGroup);

        return array_map(static fn (LadderRow $row): string => $row->entry, $rows);
    }
}
