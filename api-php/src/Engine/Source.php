<?php

declare(strict_types=1);

namespace App\Engine;

/** Origine explicite de l'occupant d'une place (ADR 0002). */
final readonly class Source
{
    private function __construct(
        public SourceType $type,
        public ?int $seed = null,
        public ?string $match = null,
    ) {
    }

    public static function seed(int $seed): self
    {
        return new self(SourceType::Seed, seed: $seed);
    }

    public static function winner(string $match): self
    {
        return new self(SourceType::Winner, match: $match);
    }

    public static function loser(string $match): self
    {
        return new self(SourceType::Loser, match: $match);
    }

    public static function entry(): self
    {
        return new self(SourceType::Entry);
    }

    public static function empty(): self
    {
        return new self(SourceType::Empty);
    }

    /** L'occupant est donné à la création, et non déduit d'un seed ou d'une autre rencontre. */
    public function isDirect(): bool
    {
        return SourceType::Entry === $this->type || SourceType::Empty === $this->type;
    }

    /** @return array{type: string, seed?: int, match?: string} */
    public function toArray(): array
    {
        $data = ['type' => $this->type->value];
        if (null !== $this->seed) {
            $data['seed'] = $this->seed;
        }
        if (null !== $this->match) {
            $data['match'] = $this->match;
        }

        return $data;
    }
}
