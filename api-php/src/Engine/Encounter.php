<?php

declare(strict_types=1);

namespace App\Engine;

/** Une rencontre (`Match` est un mot réservé en PHP). */
final class Encounter
{
    public EncounterState $state = EncounterState::Pending;
    public ?Outcome $outcome = null;

    /** Participant, `Slot::EMPTY` (personne n'avance) ou null (nul, ou pas encore connu). */
    public ?string $winner = null;
    public ?string $loser = null;

    /** @var array{int, int} manches gagnées moins perdues, par place */
    public array $gameDiff = [0, 0];

    /** @var array{int, int} somme des scores par place, plus grand = meilleur */
    public array $totals = [0, 0];

    /** @param non-empty-list<Slot> $slots */
    public function __construct(
        public readonly string $key,
        public readonly GroupKind $kind,
        /** Numéro de poule ou de heat ; 1 ailleurs. */
        public readonly int $number,
        public readonly int $round,
        public readonly int $position,
        public readonly int $bestOf,
        public array $slots,
    ) {
    }

    public function __clone()
    {
        $this->slots = array_map(static fn (Slot $slot): Slot => clone $slot, $this->slots);
    }

    /** Copie sans rien de ce que le moteur sait recalculer. */
    public function blueprint(): self
    {
        return new self($this->key, $this->kind, $this->number, $this->round, $this->position, $this->bestOf, array_map(
            static fn (Slot $slot): Slot => new Slot($slot->source, $slot->source->isDirect() ? $slot->entry : null),
            $this->slots,
        ));
    }

    public function reset(EncounterState $state): void
    {
        $this->state = $state;
        $this->outcome = $this->winner = $this->loser = null;
        $this->gameDiff = $this->totals = [0, 0];
        foreach ($this->slots as $slot) {
            $slot->score = $slot->rank = null;
        }
    }

    public function involves(string $entry): bool
    {
        return array_any($this->slots, static fn (Slot $slot): bool => $slot->entry === $entry);
    }

    /** @return list<string> participants présents, places vides exclues */
    public function present(): array
    {
        $present = [];
        foreach ($this->slots as $slot) {
            if (null !== $slot->entry && !$slot->isEmpty()) {
                $present[] = $slot->entry;
            }
        }

        return $present;
    }

    /**
     * Forme des vecteurs de `contract/vectors`.
     *
     * @return array<string, mixed>
     */
    public function toArray(): array
    {
        return [
            'key' => $this->key,
            'group' => $this->kind->isBracket() ? $this->kind->value : $this->number,
            'round' => $this->round,
            'position' => $this->position,
            'best_of' => $this->bestOf,
            'state' => $this->state->value,
            'outcome' => $this->outcome?->value,
            'winner' => Slot::EMPTY === $this->winner ? 'empty' : $this->winner,
            'slots' => array_map(static fn (Slot $slot): array => [
                'source' => $slot->source->toArray(),
                'entry' => $slot->isEmpty() ? 'empty' : $slot->entry,
                'score' => $slot->score,
            ], $this->slots),
        ];
    }
}
