<?php

declare(strict_types=1);

namespace App\Engine;

/** Double élimination, éventuellement partielle (formats/double-elimination.md). */
final class DoubleElimination extends Elimination
{
    private const string GRAND_FINAL = 'F-R1-M1';
    private const string RESET = 'F-R2-M1';

    protected function minimumEntries(): int
    {
        return 3;
    }

    protected function maximumEntries(): int
    {
        return 128;
    }

    protected function minimumSize(): int
    {
        return 4;
    }

    protected function stopAt(): int
    {
        return 1;
    }

    /** Place d'arrivée du perdant du match `$i` d'un tour de `$count` matchs (ADR 0003). */
    private static function arrival(int $step, int $i, int $count): int
    {
        if (1 === $count) {
            return 1;
        }
        $half = intdiv($count, 2);

        return match ($step % 4) {
            0 => $i,
            1 => $count + 1 - $i,
            2 => $i <= $half ? $i + $half : $i - $half,
            default => ($i <= $half ? $half : 3 * $half) + 1 - $i,
        };
    }

    protected function buildRest(int $size): void
    {
        $from = $this->config->int('losers_from_round', 1);
        EngineException::unless($from >= 1 && $from <= $this->rounds - 1, ErrorCode::InvalidConfig);
        $last = 2 * ($this->rounds - $from);
        $winner = static fn (int $round, int $position): Source => Source::winner(\sprintf('L-R%d-M%d', $round, $position));

        for ($step = 0; $step <= $this->rounds - $from; ++$step) {
            $count = $size >> ($from + $step);
            $arrivals = [];
            for ($i = 1; $i <= $count; ++$i) {
                $arrivals[self::arrival($step, $i, $count)] = Source::loser(\sprintf('W-R%d-M%d', $from + $step, $i));
            }
            if (0 === $step) {
                for ($position = 1; $position <= intdiv($count, 2); ++$position) {
                    $this->addDuel('L', GroupKind::Losers, 1, $position, $last, [$arrivals[2 * $position - 1], $arrivals[2 * $position]]);
                }
                continue;
            }
            $major = 2 * $step;
            if ($step > 1) {
                for ($position = 1; $position <= $count; ++$position) {
                    $this->addDuel('L', GroupKind::Losers, $major - 1, $position, $last, [
                        $winner($major - 2, 2 * $position - 1),
                        $winner($major - 2, 2 * $position),
                    ]);
                }
            }
            for ($position = 1; $position <= $count; ++$position) {
                $this->addDuel('L', GroupKind::Losers, $major, $position, $last, [$arrivals[$position], $winner($major - 1, $position)]);
            }
        }

        $reset = 'reset' === $this->config->string('grand_final', 'single');
        $this->addDuel('F', GroupKind::Final, 1, 1, $reset ? 2 : 1, [
            Source::winner(\sprintf('W-R%d-M1', $this->rounds)),
            $winner($last, 1),
        ]);
        if ($reset) {
            $this->addDuel('F', GroupKind::Final, 2, 1, 2, [Source::loser(self::GRAND_FINAL), Source::winner(self::GRAND_FINAL)]);
        }
    }

    protected function refresh(): void
    {
        parent::refresh();
        $first = $this->encounters[self::GRAND_FINAL] ?? null;
        $reset = $this->encounters[self::RESET] ?? null;
        if (null === $first || null === $reset || !$first->state->isOver()) {
            return;
        }
        $contested = \in_array($first->outcome, [Outcome::Played, Outcome::Forfeit], true) && $first->winner !== $first->slots[0]->entry;
        if (!$contested) {
            $reset->reset(EncounterState::Cancelled);
            foreach ($reset->slots as $slot) {
                $slot->entry = Slot::EMPTY;
            }
        }
    }

    protected function isFinal(Encounter $encounter): bool
    {
        return GroupKind::Final === $encounter->kind;
    }

    protected function exitLevel(Encounter $encounter): ?int
    {
        $round = $encounter->round;
        if (GroupKind::Final === $encounter->kind) {
            $reset = $this->encounters[self::RESET] ?? null;

            return 1 === $round && null !== $reset && EncounterState::Cancelled !== $reset->state ? null : 1000;
        }
        if (GroupKind::Losers === $encounter->kind) {
            return 100 + $round;
        }
        $from = $this->config->int('losers_from_round', 1);
        if ($round < $from) {
            return $round;
        }
        if (Outcome::DoubleForfeit === $encounter->outcome) {
            // Aurait rejoint le loser bracket à ce tour.
            return 100 + max(1, 2 * ($round - $from));
        }

        return null;
    }
}
