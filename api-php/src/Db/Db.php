<?php

declare(strict_types=1);

namespace App\Db;

use App\Fields;
use App\Json;
use Doctrine\DBAL\Connection;
use Doctrine\DBAL\ParameterType;
use Symfony\Component\Uid\Uuid;

/** Accès à la base. Le schéma vient de contract/db : rien ici ne le modifie. */
final readonly class Db
{
    /** Colonnes tenues à jour à chaque écriture, et leurs tables. */
    private const array AUTOMATIC = [
        'updated_at' => ['now()', ['accounts', 'games', 'presets', 'players', 'teams', 'tournaments', 'entries', 'stages', 'matches', 'challenges']],
        'version' => ['version + 1', ['tournaments', 'stages', 'matches']],
    ];

    public function __construct(private Connection $connection)
    {
    }

    public static function id(): string
    {
        return Uuid::v7()->toRfc4122();
    }

    /** @param array<string, scalar|null> $parameters */
    public function one(string $sql, array $parameters = []): ?Fields
    {
        $row = $this->connection->fetchAssociative($sql, $parameters, self::types($parameters));

        return false === $row ? null : new Fields($row);
    }

    /**
     * @param array<string, scalar|null> $parameters
     *
     * @return list<Fields>
     */
    public function all(string $sql, array $parameters = []): array
    {
        return array_map(
            static fn (array $row): Fields => new Fields($row),
            $this->connection->fetchAllAssociative($sql, $parameters, self::types($parameters)),
        );
    }

    /** @param array<string, scalar|null> $parameters */
    public function run(string $sql, array $parameters = []): int
    {
        return (int) $this->connection->executeStatement($sql, $parameters, self::types($parameters));
    }

    /** @param array<string, scalar|null> $values noms de colonnes écrits dans le code, jamais reçus */
    public function insert(string $table, array $values): void
    {
        $this->run(\sprintf(
            'INSERT INTO %s (%s) VALUES (:%s)',
            $table,
            implode(', ', array_keys($values)),
            implode(', :', array_keys($values)),
        ), $values);
    }

    /**
     * Insertion groupée, dont PostgreSQL convertit les valeurs selon les types de la table.
     *
     * @param list<array<string, scalar|null>> $rows mêmes colonnes dans chaque ligne
     */
    public function insertAll(string $table, array $rows): void
    {
        if ([] === $rows) {
            return;
        }
        $columns = implode(', ', array_keys($rows[0]));
        $this->run(
            "INSERT INTO $table ($columns) SELECT $columns FROM jsonb_populate_recordset(NULL::$table, CAST(:rows AS jsonb))",
            ['rows' => Json::list($rows)],
        );
    }

    /**
     * Noms de colonnes écrits dans le code, jamais reçus. `updated_at` et `version` suivent tout seuls.
     *
     * @param array<string, scalar|null> $values
     * @param array<string, scalar>      $key
     */
    public function update(string $table, array $values, array $key): int
    {
        $set = array_map(static fn (string $column): string => "$column = :$column", array_keys($values));
        foreach (self::AUTOMATIC as $column => [$expression, $tables]) {
            if (\in_array($table, $tables, true)) {
                $set[] = "$column = $expression";
            }
        }
        $parameters = $values;
        $where = [];
        foreach ($key as $column => $value) {
            $where[] = "$column = :key_$column";
            $parameters["key_$column"] = $value;
        }

        return $this->run(\sprintf('UPDATE %s SET %s WHERE %s', $table, implode(', ', $set), implode(' AND ', $where)), $parameters);
    }

    /**
     * @template T
     *
     * @param \Closure(): T $work
     *
     * @return T
     */
    public function atomic(\Closure $work): mixed
    {
        return $this->connection->transactional(static fn (): mixed => $work());
    }

    /**
     * @param array<string, scalar|null> $parameters
     *
     * @return array<string, ParameterType>
     */
    private static function types(array $parameters): array
    {
        return array_map(static fn (mixed $value): ParameterType => match (true) {
            \is_bool($value) => ParameterType::BOOLEAN,
            \is_int($value) => ParameterType::INTEGER,
            null === $value => ParameterType::NULL,
            default => ParameterType::STRING,
        }, $parameters);
    }
}
