<?php

declare(strict_types=1);

namespace App\Engine;

/** Bilan d'un participant dans un ensemble de duels. */
final class Tally
{
    public int $played = 0;
    public int $wins = 0;
    public int $draws = 0;
    public int $losses = 0;
    public int $points = 0;
    public int $gameDiff = 0;
    public int $scoreDiff = 0;
    public int $scoreFor = 0;
    public int $buchholz = 0;

    /** @return array<string, int> critères de départage, plus grand = meilleur */
    public function criteria(int $seed): array
    {
        return [
            'points' => $this->points,
            'game_diff' => $this->gameDiff,
            'score_diff' => $this->scoreDiff,
            'score_for' => $this->scoreFor,
            'wins' => $this->wins,
            'losses' => -$this->losses,
            'buchholz' => $this->buchholz,
            'seed' => $seed,
        ];
    }

    /** @return array<string, int> */
    public function stats(): array
    {
        return [
            'played' => $this->played,
            'wins' => $this->wins,
            'draws' => $this->draws,
            'losses' => $this->losses,
            'points' => $this->points,
            'game_diff' => $this->gameDiff,
            'score_diff' => $this->scoreDiff,
        ];
    }
}
