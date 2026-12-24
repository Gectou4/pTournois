<?php

declare(strict_types=1);

/** Écriture dans PostgreSQL et correspondance entre anciens et nouveaux identifiants. */
final class Target
{
    /** @var array<string, string> */
    private array $ids = [];
    /** @var array<string, PDOStatement> */
    private array $statements = [];

    public function __construct(public readonly PDO $pdo)
    {
    }

    /** @param array<string, mixed> $row */
    public function insert(string $table, array $row): void
    {
        $columns = array_keys($row);
        $sql = sprintf('INSERT INTO %s (%s) VALUES (%s)', $table, implode(', ', $columns), implode(', ', array_fill(0, count($row), '?')));
        $statement = $this->statements[$sql] ??= $this->pdo->prepare($sql);
        foreach (array_values($row) as $i => $value) {
            [$value, $type] = match (true) {
                is_bool($value) => [$value, PDO::PARAM_BOOL],
                is_int($value) => [$value, PDO::PARAM_INT],
                $value === null => [null, PDO::PARAM_NULL],
                is_array($value) => [json_encode($value, JSON_THROW_ON_ERROR | JSON_UNESCAPED_UNICODE), PDO::PARAM_STR],
                default => [$value, PDO::PARAM_STR],
            };
            $statement->bindValue($i + 1, $value, $type);
        }
        $statement->execute();
    }

    public function remember(string $entity, int|string $legacyId, string $id): string
    {
        $this->insert('legacy_ids', ['entity' => $entity, 'legacy_id' => (string) $legacyId, 'id' => $id]);
        return $this->ids["$entity:$legacyId"] = $id;
    }

    public function find(string $entity, int|string|null $legacyId): ?string
    {
        return $this->ids["$entity:$legacyId"] ?? null;
    }

    public static function uuid(): string
    {
        static $last = 0, $sequence = 0;
        $now = (int) (microtime(true) * 1000);
        // Compteur monotone sur 12 bits (RFC 9562, § 6.2) : l'ordre de création est conservé.
        if ($now <= $last) {
            if (++$sequence > 0xFFF) {
                $last++;
                $sequence = 0;
            }
        } else {
            $last = $now;
            $sequence = 0;
        }
        $random = bin2hex(random_bytes(8));
        $variant = dechex(8 | (hexdec($random[0]) & 3));
        $hex = sprintf('%012x7%03x', $last, $sequence) . $variant . substr($random, 1);
        return implode('-', [substr($hex, 0, 8), substr($hex, 8, 4), substr($hex, 12, 4), substr($hex, 16, 4), substr($hex, 20)]);
    }
}
