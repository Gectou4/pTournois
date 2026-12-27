<?php

declare(strict_types=1);

namespace App\Engine;

/** Ligne de classement. */
final readonly class Row
{
    /**
     * @param array<string, int>   $stats
     * @param array{int, int}|null $placement palier partagé, pour les arbres
     * @param int                  $played    matchs ou courses joués, pour comparer des groupes inégaux
     */
    public function __construct(
        public int $rank,
        public string $entry,
        public array $stats = [],
        public ?array $placement = null,
        public ?EntryStatus $status = null,
        public int $played = 0,
    ) {
    }

    /** Compare deux moyennes par match joué, par produit en croix d'entiers. */
    public static function compareRatio(self $a, self $b, string $stat): int
    {
        return $a->stats[$stat] * max($b->played, 1) <=> $b->stats[$stat] * max($a->played, 1);
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        $data = ['rank' => $this->rank, 'entry' => $this->entry] + $this->stats;
        if (null !== $this->placement) {
            $data['placement'] = ['from' => $this->placement[0], 'to' => $this->placement[1]];
        }
        if (null !== $this->status) {
            $data['status'] = $this->status->value;
        }

        return $data;
    }
}
