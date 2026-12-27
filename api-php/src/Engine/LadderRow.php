<?php

declare(strict_types=1);

namespace App\Engine;

final class LadderRow
{
    public int $wins = 0;
    public int $draws = 0;
    public int $losses = 0;
    public ?\DateTimeImmutable $lastPlayedAt = null;

    public function __construct(public readonly string $entry, public int $rating)
    {
    }

    /** @return array{entry: string, rating: int, wins: int, draws: int, losses: int} */
    public function toArray(): array
    {
        return ['entry' => $this->entry, 'rating' => $this->rating, 'wins' => $this->wins, 'draws' => $this->draws, 'losses' => $this->losses];
    }
}
