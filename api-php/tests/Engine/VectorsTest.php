<?php

declare(strict_types=1);

namespace App\Tests\Engine;

use App\Engine\Decision;
use App\Engine\Elo;
use App\Engine\ResultUnit;
use App\Engine\Ruleset;
use App\Engine\Seeded;
use App\Engine\Seeding;
use App\Engine\StageEngine;
use App\Engine\StageFactory;
use App\Engine\StageType;
use PHPUnit\Framework\Attributes\DataProvider;

/** Joue tous les cas de `contract/vectors`. */
final class VectorsTest extends VectorCase
{
    public function testEveryVectorIsRead(): void
    {
        self::assertCount(self::EXPECTED_FILES, self::files());
        self::assertCount(self::EXPECTED_FILES - 4, iterator_to_array(self::scenarios()));
    }

    #[DataProvider('scenarios')]
    public function testScenario(string $file): void
    {
        $this->play(self::scenario($file), null);
    }

    /** Une étape relue depuis son instantané se comporte comme celle restée en mémoire. */
    #[DataProvider('scenarios')]
    public function testScenarioRestoredAfterEachStep(string $file): void
    {
        $case = self::scenario($file);
        $this->play($case, static function (StageEngine $engine) use ($case): StageEngine {
            $restored = StageFactory::create(
                StageType::from($case['stage_type']),
                $case['config'],
                $case['entries'],
                new Ruleset(Decision::from($case['ruleset']['decision']), ResultUnit::from($case['ruleset']['result_unit']), $case['ruleset']['best_of']),
            );
            $restored->restore($engine->snapshot());

            return $restored;
        });
    }

    public function testBracketOrder(): void
    {
        /** @var array{cases: list<array{size: int, expect: list<int>}>} $table */
        $table = self::load(self::directory().'/seeding/bracket-order.json');
        foreach ($table['cases'] as $case) {
            self::assertSame($case['expect'], Seeding::bracketOrder($case['size']));
        }
    }

    public function testSerpentine(): void
    {
        /** @var array{cases: list<array{entries: int, groups: int, expect: list<list<int>>}>} $table */
        $table = self::load(self::directory().'/seeding/serpentine.json');
        foreach ($table['cases'] as $case) {
            self::assertSame($case['expect'], Seeding::serpentine(range(1, $case['entries']), $case['groups']));
        }
    }

    public function testAvoidSameGroup(): void
    {
        /** @var array{cases: list<array{label: string, seeds: list<array{group: int, rank: int, entry: string}>, expect: list<string>}>} $table */
        $table = self::load(self::directory().'/seeding/avoid-same-group.json');
        foreach ($table['cases'] as $case) {
            $seeds = array_map(static fn (array $seed): Seeded => new Seeded($seed['group'], $seed['rank'], $seed['entry']), $case['seeds']);
            $actual = array_map(static fn (Seeded $seed): string => $seed->entry, Seeding::separateGroups($seeds));
            self::assertSame($case['expect'], $actual, $case['label']);
        }
    }

    public function testElo(): void
    {
        /** @var array{cases: list<array{rating_a: int, rating_b: int, k_factor: int, max_diff: int, result: 'win'|'draw'|'loss', expect: int}>} $table */
        $table = self::load(self::directory().'/ladder/elo.json');
        foreach ($table['cases'] as $i => $case) {
            $half = ['win' => 2, 'draw' => 1, 'loss' => 0][$case['result']];
            self::assertSame($case['expect'], Elo::delta($case['rating_a'], $case['rating_b'], $half, $case['k_factor'], $case['max_diff']), "cas $i");
        }
    }
}
