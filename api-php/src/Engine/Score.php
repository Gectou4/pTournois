<?php

declare(strict_types=1);

namespace App\Engine;

/** Issue d'un duel calculée à partir de ses manches (domain.md, § 3). */
final readonly class Score
{
    /**
     * @param array{int, int} $score    score affiché
     * @param 0|1|null        $winner   indice de la place gagnante
     * @param array{int, int} $gameDiff
     * @param array{int, int} $totals   sommes des scores, plus grand = meilleur
     */
    private function __construct(
        public Outcome $outcome,
        public array $score,
        public ?int $winner,
        public array $gameDiff,
        public array $totals,
    ) {
    }

    public static function of(Ruleset $ruleset, int $bestOf, Result $result, bool $drawAllowed): self
    {
        $need = 1 === $bestOf % 2 ? intdiv($bestOf, 2) + 1 : $bestOf;

        return null === $result->games
            ? self::forfeit($result->forfeits, $need)
            : self::played($ruleset, $bestOf, $need, $result->games, $drawAllowed);
    }

    /** @param list<int> $slots */
    private static function forfeit(array $slots, int $need): self
    {
        EngineException::unless(\in_array($slots, [[1], [2], [1, 2], [2, 1]], true), ErrorCode::InvalidResult);
        if (2 === \count($slots)) {
            return new self(Outcome::DoubleForfeit, [0, 0], null, [0, 0], [0, 0]);
        }

        return [2] === $slots
            ? new self(Outcome::Forfeit, [$need, 0], 0, [$need, -$need], [0, 0])
            : new self(Outcome::Forfeit, [0, $need], 1, [-$need, $need], [0, 0]);
    }

    /** @param list<list<int|null>> $games */
    private static function played(Ruleset $ruleset, int $bestOf, int $need, array $games, bool $drawAllowed): self
    {
        $sign = $ruleset->unit->lowestWins() ? -1 : 1;
        $earlyStop = Decision::Games === $ruleset->decision && 1 === $bestOf % 2;
        $wonA = $wonB = $totalA = $totalB = 0;

        foreach ($games as $i => $game) {
            EngineException::unless(2 === \count($game) && isset($game[0], $game[1]), ErrorCode::InvalidResult);
            [$a, $b] = $game;
            if ($earlyStop) {
                EngineException::unless(max($wonA, $wonB) < $need && $a !== $b, ErrorCode::InvalidResult);
            } elseif ($i >= $bestOf) {
                // Manche décisive : seulement si l'égalité est interdite et persiste.
                $tied = null === self::winner($ruleset->decision, $wonA, $wonB, $totalA, $totalB);
                EngineException::unless(!$drawAllowed && $tied, ErrorCode::InvalidResult);
            }
            $totalA += $sign * $a;
            $totalB += $sign * $b;
            if ($a !== $b) {
                $sign * $a > $sign * $b ? ++$wonA : ++$wonB;
            }
        }
        EngineException::unless($earlyStop ? max($wonA, $wonB) === $need : \count($games) >= $bestOf, ErrorCode::InvalidResult);

        $winner = self::winner($ruleset->decision, $wonA, $wonB, $totalA, $totalB);
        EngineException::unless(null !== $winner || $drawAllowed, ErrorCode::DrawNotAllowed);

        return new self(
            Outcome::Played,
            Decision::Aggregate === $ruleset->decision ? [$sign * $totalA, $sign * $totalB] : [$wonA, $wonB],
            $winner,
            [$wonA - $wonB, $wonB - $wonA],
            [$totalA, $totalB],
        );
    }

    /** @return 0|1|null */
    private static function winner(Decision $decision, int $wonA, int $wonB, int $totalA, int $totalB): ?int
    {
        $order = match ($decision) {
            Decision::Games => $wonB <=> $wonA,
            Decision::Aggregate => $totalB <=> $totalA,
            Decision::GamesThenAggregate => [$wonB, $totalB] <=> [$wonA, $totalA],
        };

        return match (true) {
            $order < 0 => 0,
            $order > 0 => 1,
            default => null,
        };
    }
}
