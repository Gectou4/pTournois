<?php

declare(strict_types=1);

namespace App\Engine;

final readonly class GroupStanding
{
    /** @param list<Row> $rows */
    public function __construct(public int $group, public array $rows)
    {
    }

    /** @return array{group: int, rows: list<array<string, mixed>>} */
    public function toArray(): array
    {
        return ['group' => $this->group, 'rows' => array_map(static fn (Row $row): array => $row->toArray(), $this->rows)];
    }
}
