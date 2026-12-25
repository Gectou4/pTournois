<?php

declare(strict_types=1);

namespace App\Tests\Engine;

use App\Engine\Decision;
use App\Engine\Encounter;
use App\Engine\EngineException;
use App\Engine\ErrorCode;
use App\Engine\GroupKind;
use App\Engine\Result;
use App\Engine\ResultUnit;
use App\Engine\Row;
use App\Engine\Ruleset;
use App\Engine\Slot;
use App\Engine\Snapshot;
use App\Engine\Source;
use App\Engine\StageEngine;
use App\Engine\StageFactory;
use App\Engine\StageType;
use PHPUnit\Framework\Attributes\DataProvider;
use PHPUnit\Framework\TestCase;

/** Comportements que les vecteurs communs ne couvrent pas. */
final class StageTest extends TestCase
{
    /** @param array<string, mixed> $config */
    private static function stage(StageType $type, int $entries, array $config = []): StageEngine
    {
        $names = [];
        for ($i = 1; $i <= $entries; ++$i) {
            $names[] = "e$i";
        }

        return StageFactory::create($type, $config, $names, new Ruleset(Decision::Games, ResultUnit::Score, 1));
    }

    /** @param \Closure(): mixed $operation */
    private static function assertRefused(ErrorCode $expected, \Closure $operation): void
    {
        try {
            $operation();
        } catch (EngineException $error) {
            self::assertSame($expected, $error->error);

            return;
        }
        self::fail('Opération acceptée au lieu de '.$expected->value);
    }

    /** @return list<array<string, mixed>> */
    private static function describe(StageEngine $stage): array
    {
        return array_map(static fn (Encounter $encounter): array => $encounter->toArray(), $stage->encounters());
    }

    /** domain.md, § 5.5 : une correction est refusée dès que le tour suivant est généré. */
    public function testSwissCorrectionStopsAtTheNextRound(): void
    {
        $stage = self::stage(StageType::Swiss, 4);
        foreach ($stage->generate() as $encounter) {
            $stage->record($encounter->key, Result::played([[1, 0]]));
        }
        $stage->record('S-R1-M1', Result::played([[0, 1]]));
        $stage->generate();
        $before = self::describe($stage);

        self::assertRefused(ErrorCode::DownstreamStarted, static fn (): array => $stage->record('S-R1-M1', Result::played([[1, 0]])));
        self::assertSame($before, self::describe($stage));
    }

    public function testRefusedGenerationLeavesNothingBehind(): void
    {
        $stage = self::stage(StageType::SingleElimination, 8, [
            'best_of_overrides' => [['bracket' => 'winners', 'rounds_from_end' => 1, 'best_of' => 2]],
        ]);
        self::assertRefused(ErrorCode::InvalidConfig, static fn (): array => $stage->generate());
        self::assertSame([], $stage->encounters());
        self::assertFalse($stage->isComplete());
    }

    /** Un arbre importé garde ses liens : ici, les demi-finales alimentent la finale en ordre inverse. */
    public function testRestoredBracketKeepsItsOwnLinks(): void
    {
        $duel = static fn (string $key, int $round, int $position, Source $a, Source $b): Encounter => new Encounter(
            $key, GroupKind::Winners, 1, $round, $position, 1, [new Slot($a), new Slot($b)],
        );
        $stage = self::stage(StageType::SingleElimination, 4);
        $stage->restore(new Snapshot([
            $duel('W-R1-M1', 1, 1, Source::seed(1), Source::seed(2)),
            $duel('W-R1-M2', 1, 2, Source::seed(3), Source::seed(4)),
            $duel('W-R2-M1', 2, 1, Source::winner('W-R1-M2'), Source::winner('W-R1-M1')),
        ], ['W-R1-M1' => Result::played([[1, 0]])]));

        $changed = $stage->record('W-R1-M2', Result::played([[0, 1]]));

        self::assertSame(['W-R1-M2', 'W-R2-M1'], array_map(static fn (Encounter $encounter): string => $encounter->key, $changed));
        self::assertSame(['e4', 'e1'], $changed[1]->present());
        $stage->record('W-R2-M1', Result::played([[1, 0]]));
        self::assertTrue($stage->isComplete());
        self::assertSame(['e4', 'e1', 'e2', 'e3'], array_map(static fn (Row $row): string => $row->entry, $stage->standings()[0]->rows));
    }

    /** L'ordre de lecture en base n'est pas forcément celui des dépendances. */
    public function testRestoreAcceptsAnyOrder(): void
    {
        $stage = self::stage(StageType::DoubleElimination, 8, ['grand_final' => 'reset']);
        $stage->generate();
        $stage->record('W-R1-M1', Result::played([[1, 0]]));
        $snapshot = $stage->snapshot();
        $other = self::stage(StageType::DoubleElimination, 8, ['grand_final' => 'reset']);
        $other->restore(new Snapshot(array_reverse($snapshot->encounters), $snapshot->results));

        $byKey = static fn (StageEngine $engine): array => array_column(self::describe($engine), null, 'key');
        self::assertEqualsCanonicalizing($byKey($stage), $byKey($other));
        $stage->record('W-R1-M2', Result::played([[1, 0]]));
        $other->record('W-R1-M2', Result::played([[1, 0]]));
        self::assertEqualsCanonicalizing($byKey($stage), $byKey($other));
    }

    public function testRefusedPoolsAreNotKept(): void
    {
        $stage = self::stage(StageType::RoundRobin, 33);
        self::assertRefused(ErrorCode::InvalidConfig, static fn (): array => $stage->generate());
        self::assertSame([], $stage->snapshot()->pools);
        self::assertSame([], $stage->standings());
    }

    /** @return iterable<string, array{StageType, int, array<string, mixed>}> */
    public static function invalidConfigurations(): iterable
    {
        yield 'critère sans objet en poules' => [StageType::RoundRobin, 4, ['tie_breakers' => ['buchholz']]];
        yield 'type de valeur' => [StageType::RoundRobin, 4, ['groups' => 'deux']];
        yield 'aucune poule' => [StageType::RoundRobin, 4, ['groups' => 0]];
        yield 'seuil isolé' => [StageType::Swiss, 8, ['wins_to_advance' => 3]];
        yield 'suisse trop grand' => [StageType::Swiss, 257, []];
        yield 'arrêt hors puissance de 2' => [StageType::SingleElimination, 8, ['stop_at' => 3]];
        yield 'barème croissant' => [StageType::FfaPoints, 4, ['heat_size' => 4, 'points_table' => [1, 2], 'rounds' => [[]]]];
        yield 'série vide en poules' => [StageType::RoundRobin, 4, ['best_of' => 0]];
        yield 'poule trop grande' => [StageType::RoundRobin, 33, []];
        yield 'seuil nul' => [StageType::Swiss, 8, ['wins_to_advance' => 0, 'losses_to_eliminate' => 3]];
        yield 'aucun tour suisse' => [StageType::Swiss, 8, ['rounds' => 0]];
        yield 'heat sans course' => [StageType::FfaPoints, 4, ['heat_size' => 4, 'points_table' => [1], 'rounds' => [['games' => 0]]]];
        yield 'FFA sans tour' => [StageType::FfaPoints, 4, ['heat_size' => 4, 'points_table' => [1], 'rounds' => []]];
    }

    /** @param array<string, mixed> $config */
    #[DataProvider('invalidConfigurations')]
    public function testInvalidConfiguration(StageType $type, int $entries, array $config): void
    {
        self::assertRefused(ErrorCode::InvalidConfig, static fn (): array => self::stage($type, $entries, $config)->generate());
    }
}
