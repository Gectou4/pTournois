<?php

declare(strict_types=1);

namespace App\Engine;

/** Élimination simple (formats/single-elimination.md). */
final class SingleElimination extends Elimination
{
    protected function minimumEntries(): int
    {
        return 2;
    }

    protected function maximumEntries(): int
    {
        return 256;
    }

    protected function minimumSize(): int
    {
        return 2;
    }

    private function hasThirdPlace(): bool
    {
        return $this->config->bool('third_place_match');
    }

    protected function buildRest(int $size): void
    {
        if (!$this->hasThirdPlace()) {
            return;
        }
        EngineException::unless(\count($this->entries) >= 4 && 1 === $this->stopAt(), ErrorCode::InvalidConfig);
        $this->addDuel('P', GroupKind::ThirdPlace, 1, 1, 1, [
            Source::loser(\sprintf('W-R%d-M1', $this->rounds - 1)),
            Source::loser(\sprintf('W-R%d-M2', $this->rounds - 1)),
        ]);
    }

    protected function isFinal(Encounter $encounter): bool
    {
        return GroupKind::Winners === $encounter->kind && $encounter->round === $this->rounds;
    }

    protected function exitLevel(Encounter $encounter): ?int
    {
        $playsForThird = $this->hasThirdPlace() && $encounter->round === $this->rounds - 1;

        return $playsForThird && Outcome::DoubleForfeit !== $encounter->outcome ? null : $encounter->round;
    }
}
