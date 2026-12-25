<?php

declare(strict_types=1);

namespace App;

/** Lecture typée d'une ligne de la base ou d'un corps déjà validé. Un type inattendu est un défaut du programme. */
final readonly class Fields
{
    /** @param array<array-key, mixed> $values */
    public function __construct(public array $values)
    {
    }

    public function has(string $name): bool
    {
        return \array_key_exists($name, $this->values);
    }

    public function string(string $name): string
    {
        return $this->optionalString($name) ?? throw $this->unexpected($name);
    }

    public function optionalString(string $name): ?string
    {
        $value = $this->values[$name] ?? null;

        return null === $value || \is_string($value) ? $value : throw $this->unexpected($name);
    }

    public function int(string $name): int
    {
        return $this->optionalInt($name) ?? throw $this->unexpected($name);
    }

    public function optionalInt(string $name): ?int
    {
        $value = $this->values[$name] ?? null;
        // JSON : 4.0 est un entier.
        if (\is_float($value) && (float) (int) $value === $value) {
            return (int) $value;
        }

        return null === $value || \is_int($value) ? $value : throw $this->unexpected($name);
    }

    public function bool(string $name): bool
    {
        $value = $this->values[$name] ?? null;

        return \is_bool($value) ? $value : throw $this->unexpected($name);
    }

    /** @return array<array-key, mixed> */
    public function array(string $name): array
    {
        $value = $this->values[$name] ?? [];

        return \is_array($value) ? $value : throw $this->unexpected($name);
    }

    public function child(string $name): self
    {
        return new self($this->array($name));
    }

    /** @return list<self> */
    public function children(string $name): array
    {
        return array_values(array_map(
            fn (mixed $value): self => \is_array($value) ? new self($value) : throw $this->unexpected($name),
            $this->array($name),
        ));
    }

    /** @return list<string> */
    public function strings(string $name): array
    {
        return array_values(array_map(
            fn (mixed $value): string => \is_string($value) ? $value : throw $this->unexpected($name),
            $this->array($name),
        ));
    }

    /** Colonne `jsonb`. */
    public function json(string $name): self
    {
        $value = json_decode($this->string($name), true, 512, \JSON_THROW_ON_ERROR);

        return \is_array($value) ? new self($value) : throw $this->unexpected($name);
    }

    /** Colonne `timestamptz`, en RFC 3339 et en UTC. */
    public function time(string $name): string
    {
        return $this->optionalTime($name) ?? throw $this->unexpected($name);
    }

    public function optionalTime(string $name): ?string
    {
        $value = $this->optionalString($name);

        return null === $value ? null : new \DateTimeImmutable($value)->setTimezone(new \DateTimeZone('UTC'))->format('Y-m-d\TH:i:s\Z');
    }

    private function unexpected(string $name): \UnexpectedValueException
    {
        return new \UnexpectedValueException(\sprintf('Champ « %s » absent ou de type inattendu.', $name));
    }
}
