<?php

declare(strict_types=1);

namespace App\Engine;

/** Lecture typée d'une configuration JSON. Une valeur de mauvais type est une configuration invalide. */
final readonly class Options
{
    /** @param array<array-key, mixed> $values */
    public function __construct(private array $values)
    {
    }

    public function has(string $name): bool
    {
        return isset($this->values[$name]);
    }

    public function int(string $name, int $default): int
    {
        return $this->optionalInt($name) ?? $default;
    }

    public function optionalInt(string $name): ?int
    {
        $value = $this->values[$name] ?? null;
        EngineException::unless(null === $value || \is_int($value), ErrorCode::InvalidConfig);

        return $value;
    }

    /** `null` désactive le réglage, alors qu'une clé absente prend la valeur par défaut. */
    public function limit(string $name, int $default): ?int
    {
        return \array_key_exists($name, $this->values) ? $this->optionalInt($name) : $default;
    }

    public function bool(string $name): bool
    {
        return true === ($this->values[$name] ?? false);
    }

    public function string(string $name, string $default): string
    {
        $value = $this->values[$name] ?? $default;
        EngineException::unless(\is_string($value), ErrorCode::InvalidConfig);

        return $value;
    }

    /** @return list<int> */
    public function ints(string $name): array
    {
        $values = [];
        foreach ($this->items($name) as $value) {
            EngineException::unless(\is_int($value), ErrorCode::InvalidConfig);
            $values[] = $value;
        }

        return $values;
    }

    /** @return list<string> */
    public function strings(string $name): array
    {
        $values = [];
        foreach ($this->items($name) as $value) {
            EngineException::unless(\is_string($value), ErrorCode::InvalidConfig);
            $values[] = $value;
        }

        return $values;
    }

    /** @return list<self> */
    public function children(string $name): array
    {
        $children = [];
        foreach ($this->items($name) as $value) {
            EngineException::unless(\is_array($value), ErrorCode::InvalidConfig);
            $children[] = new self($value);
        }

        return $children;
    }

    /** @return array<array-key, mixed> */
    private function items(string $name): array
    {
        $value = $this->values[$name] ?? [];
        EngineException::unless(\is_array($value), ErrorCode::InvalidConfig);

        return $value;
    }

    public function child(string $name): ?self
    {
        $value = $this->values[$name] ?? null;
        EngineException::unless(null === $value || \is_array($value), ErrorCode::InvalidConfig);

        return null === $value ? null : new self($value);
    }
}
