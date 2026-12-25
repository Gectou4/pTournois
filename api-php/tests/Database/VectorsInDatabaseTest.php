<?php

declare(strict_types=1);

namespace App\Tests\Database;

use App\Db\Db;
use App\Engine\EngineException;
use App\Engine\Result;
use App\Engine\StageEngine;
use App\Fields;
use App\Json;
use App\Tests\Engine\VectorCase;
use App\Tournament\Board;
use App\Tournament\LadderStore;
use App\Tournament\Matches;
use App\Tournament\StageStore;
use Doctrine\DBAL\Connection;
use Doctrine\DBAL\DriverManager;
use Doctrine\DBAL\Tools\DsnParser;
use PHPUnit\Framework\Attributes\DataProvider;

/**
 * Rejoue les vecteurs en enregistrant puis en relisant l'étape après chaque opération.
 * Demande une base à jour dans TEST_DATABASE_URL ; chaque cas y est annulé à la fin.
 *
 * @phpstan-import-type Scenario from VectorCase
 * @phpstan-import-type Step from VectorCase
 */
final class VectorsInDatabaseTest extends VectorCase
{
    private Connection $connection;
    private Db $db;
    private Matches $matches;

    protected function setUp(): void
    {
        $url = getenv('TEST_DATABASE_URL');
        if (false === $url) {
            self::markTestSkipped('TEST_DATABASE_URL absent : voir tests/conformance.sh.');
        }
        $this->connection = DriverManager::getConnection(new DsnParser(['postgresql' => 'pdo_pgsql'])->parse($url));
        $this->connection->beginTransaction();
        $this->db = new Db($this->connection);
        $this->matches = new Matches($this->db);
    }

    protected function tearDown(): void
    {
        if (isset($this->connection)) {
            $this->connection->rollBack();
            $this->connection->close();
        }
    }

    #[DataProvider('scenarios')]
    public function testScenario(string $file): void
    {
        [$case, $stage, $ruleset] = $this->prepare(self::scenario($file));
        if ('ladder' === $case['stage_type']) {
            $this->playLadder($case, $stage, $ruleset);

            return;
        }
        $store = new StageStore($this->db, $this->matches);
        $board = null;
        $this->play(
            $case,
            function (StageEngine $engine, array $step) use ($store, &$board, $stage, $ruleset): StageEngine {
                self::assertInstanceOf(Board::class, $board);
                self::assertSame($engine, $board->engine);
                $store->save($board);
                $games = $step['result']['games'] ?? null;
                if ('record' === $step['op'] && null !== $games && !isset($step['expect']['error'])) {
                    $this->writeGames($stage->string('id'), $step['match'] ?? '', $games);
                }
                $this->connection->executeStatement('SET CONSTRAINTS ALL IMMEDIATE');
                $board = $store->load($stage, $ruleset);
                // Enregistrer sans rien changer ne doit rien écrire.
                $versions = $this->versions($stage->string('id'));
                $store->save($board);
                self::assertSame($versions, $this->versions($stage->string('id')));

                return $board->engine;
            },
            static function () use ($store, &$board, $stage, $ruleset): StageEngine {
                $board = $store->load($stage, $ruleset);

                return $board->engine;
            },
        );
    }

    /**
     * @param Scenario $case
     *
     * @return array{Scenario, Fields, Fields} cas où chaque participant porte l'UUID de sa ligne, étape et ruleset
     */
    private function prepare(array $case): array
    {
        $tournament = Db::id();
        $stage = Db::id();
        $ids = [];
        foreach ($case['entries'] as $name) {
            $ids[$name] = Db::id();
        }
        $game = $this->db->one('SELECT id FROM games LIMIT 1') ?? self::fail('Aucun jeu : lancer migrate.sh --seed.');
        $this->db->insert('tournaments', [
            'id' => $tournament, 'slug' => 'vecteur-'.$tournament, 'name' => 'Vecteur', 'game_id' => $game->string('id'),
            'participation' => 'coop', 'ruleset' => Json::object($case['ruleset']),
        ]);
        $this->db->insert('stages', [
            'id' => $stage, 'tournament_id' => $tournament, 'position' => 1, 'name' => 'Vecteur', 'type' => $case['stage_type'], 'config' => Json::object($case['config']),
        ]);
        foreach ($case['entries'] as $i => $name) {
            $this->db->insert('entries', ['id' => $ids[$name], 'tournament_id' => $tournament, 'kind' => 'coop', 'display_name' => $name]);
            $this->db->insert('stage_entries', ['stage_id' => $stage, 'entry_id' => $ids[$name], 'tournament_id' => $tournament, 'seed' => $i + 1]);
        }
        /** @var Scenario $renamed */
        $renamed = self::rename($case, $ids);

        return [
            $renamed,
            $this->db->one('SELECT * FROM stages WHERE id = :id', ['id' => $stage]) ?? self::fail(),
            new Fields($case['ruleset']),
        ];
    }

    /** @param array<string, string> $ids */
    private static function rename(mixed $value, array $ids): mixed
    {
        if (!\is_array($value)) {
            return \is_string($value) ? $ids[$value] ?? $value : $value;
        }
        $renamed = [];
        foreach ($value as $key => $child) {
            $renamed[$ids[$key] ?? $key] = self::rename($child, $ids);
        }

        return $renamed;
    }

    private function matchId(string $stage, string $key): string
    {
        return $this->db->one('SELECT id FROM matches WHERE stage_id = :stage AND key = :key', ['stage' => $stage, 'key' => $key])?->string('id')
            ?? self::fail("Rencontre $key absente.");
    }

    /** @param list<list<int|null>> $games */
    private function writeGames(string $stage, string $key, array $games): void
    {
        $id = $this->matchId($stage, $key);
        $this->db->run('DELETE FROM match_games WHERE match_id = :id', ['id' => $id]);
        foreach ($games as $i => $values) {
            $this->db->insert('match_games', ['match_id' => $id, 'number' => $i + 1]);
            foreach ($values as $slot => $value) {
                $this->db->insert('game_results', ['match_id' => $id, 'game_number' => $i + 1, 'slot' => $slot + 1, 'value' => $value]);
            }
        }
    }

    /** @return array<string, int> */
    private function versions(string $stage): array
    {
        $versions = [];
        foreach ($this->db->all('SELECT key, version FROM matches WHERE stage_id = :id ORDER BY key', ['id' => $stage]) as $row) {
            $versions[$row->string('key')] = $row->int('version');
        }

        return $versions;
    }

    /** @param Scenario $case */
    private function playLadder(array $case, Fields $stage, Fields $ruleset): void
    {
        $store = new LadderStore($this->db, $this->matches);
        $store->open($stage);
        $ids = [];
        foreach ($case['steps'] as $i => $step) {
            if ('record' !== $step['op']) {
                continue;
            }
            $key = $step['match'] ?? '';
            [$a, $b] = $step['entries'] ?? ['', ''];
            $at = $step['completed_at'] ?? '2026-01-01T00:00:00Z';
            if ($a === $b && '' !== $a) {
                // La base et l'API refusent déjà de créer cette rencontre.
                continue;
            }
            $ids[$key] ??= $store->createMatch($stage, $ruleset->int('best_of'), $a, $b, $at);
            if ('' !== $a) {
                // Un vecteur corrige aussi les participants, ce que l'API ne permet pas.
                $this->db->run('DELETE FROM match_slots WHERE match_id = :id', ['id' => $ids[$key]]);
                foreach ([$a, $b] as $slot => $entry) {
                    $this->db->insert('match_slots', [
                        'match_id' => $ids[$key], 'stage_id' => $stage->string('id'), 'number' => $slot + 1, 'source_type' => 'entry', 'entry_id' => $entry,
                    ]);
                }
            }
            try {
                if ($step['cancelled'] ?? false) {
                    $store->reset($ids[$key], 'cancelled');
                } else {
                    $store->record($this->matches->one($ids[$key]), $ruleset, self::toResult($step), $at);
                    $games = $step['result']['games'] ?? null;
                    if (null !== $games) {
                        $this->writeGames($stage->string('id'), $this->matches->one($ids[$key])->string('key'), $games);
                    }
                }
            } catch (EngineException $error) {
                self::assertSame($step['expect']['error'] ?? null, $error->error->value, "étape $i");
                continue;
            }
            $store->replay($stage, $ruleset);
            self::assertEquals($step['expect']['ratings'] ?? null, $this->ratings($stage->string('id')), "étape $i");
        }
        $this->addToAssertionCount(1);
    }

    /** @return array<string, int> */
    private function ratings(string $stage): array
    {
        $ratings = [];
        foreach ($this->db->all('SELECT entry_id, rating FROM ladder_ratings WHERE stage_id = :id', ['id' => $stage]) as $row) {
            $ratings[$row->string('entry_id')] = $row->int('rating');
        }

        return $ratings;
    }
}
