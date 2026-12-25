<?php

declare(strict_types=1);

namespace App\Tests\Engine;

use App\Engine\Decision;
use App\Engine\Duel;
use App\Engine\Encounter;
use App\Engine\EngineException;
use App\Engine\GroupStanding;
use App\Engine\Ladder;
use App\Engine\LadderRow;
use App\Engine\Options;
use App\Engine\QualificationRule;
use App\Engine\Result;
use App\Engine\ResultUnit;
use App\Engine\Ruleset;
use App\Engine\StageEngine;
use App\Engine\StageFactory;
use App\Engine\StageType;
use PHPUnit\Framework\TestCase;

/**
 * Lit et joue les cas de `contract/vectors`, à l'identique et dans l'ordre.
 *
 * @phpstan-type RawResult array{games?: list<list<int|null>>, forfeit?: list<int>}
 * @phpstan-type Step array{op: string, expect: array<string, mixed>, match?: string, result?: RawResult, entry?: string, rule?: array<string, mixed>, entries?: list<string>, completed_at?: string, cancelled?: bool, as_of?: string, joined_at?: string}
 * @phpstan-type Scenario array{stage_type: string, ruleset: array{decision: string, result_unit: string, best_of: int}, config: array<string, mixed>, entries: list<string>, steps: list<Step>}
 */
abstract class VectorCase extends TestCase
{
    protected const int EXPECTED_FILES = 123;

    protected static function directory(): string
    {
        $configured = getenv('VECTORS_DIR');

        return false === $configured ? \dirname(__DIR__, 3).'/contract/vectors' : $configured;
    }

    /** @return array<array-key, mixed> */
    protected static function load(string $path): array
    {
        $data = json_decode((string) file_get_contents($path), true, 512, \JSON_THROW_ON_ERROR);
        self::assertIsArray($data);

        return $data;
    }

    /** @return list<string> */
    protected static function files(): array
    {
        return array_values(array_filter(glob(self::directory().'/*/*.json') ?: []));
    }

    /** @return iterable<string, array{string}> */
    public static function scenarios(): iterable
    {
        foreach (self::files() as $file) {
            if (isset(self::load($file)['steps'])) {
                yield basename(\dirname($file)).'/'.basename($file, '.json') => [$file];
            }
        }
    }

    /** @return Scenario */
    protected static function scenario(string $file): array
    {
        /** @var Scenario $case */
        $case = self::load($file);

        return $case;
    }

    /**
     * @param Scenario                                           $case
     * @param (\Closure(StageEngine, Step): StageEngine)|null    $reload rend l'étape relue après chaque opération
     * @param (\Closure(): StageEngine)|null                     $create
     */
    protected function play(array $case, ?\Closure $reload, ?\Closure $create = null): void
    {
        $type = StageType::from($case['stage_type']);
        $ruleset = new Ruleset(
            Decision::from($case['ruleset']['decision']),
            ResultUnit::from($case['ruleset']['result_unit']),
            $case['ruleset']['best_of'],
        );
        if (StageType::Ladder === $type) {
            $ladder = new Ladder(new Options($case['config']), $case['entries'], $ruleset);
            foreach ($case['steps'] as $i => $step) {
                self::assertExpected($step['expect'], static fn (): array => self::ladderStep($ladder, $step, $case['entries']), $i);
            }

            return;
        }

        $create ??= static fn (): StageEngine => StageFactory::create($type, $case['config'], $case['entries'], $ruleset);
        $engine = null;
        foreach ($case['steps'] as $i => $step) {
            self::assertExpected($step['expect'], static function () use (&$engine, $create, $step): array {
                $engine ??= $create();

                return self::stageStep($engine, $step);
            }, $i);
            if (null !== $reload && $engine instanceof StageEngine) {
                $before = self::describe($engine);
                $engine = $reload($engine, $step);
                self::assertSame($before, self::describe($engine), "étape $i, après relecture");
            }
        }
    }

    /** @return list<array<string, mixed>> */
    protected static function describe(StageEngine $engine): array
    {
        return self::encounters($engine->encounters());
    }

    /**
     * @param list<Encounter> $encounters
     *
     * @return list<array<string, mixed>>
     */
    protected static function encounters(array $encounters): array
    {
        return array_map(static fn (Encounter $encounter): array => $encounter->toArray(), $encounters);
    }

    /**
     * @param Step $step
     *
     * @return array<string, mixed>
     */
    protected static function stageStep(StageEngine $engine, array $step): array
    {
        return match ($step['op']) {
            'generate' => ['matches' => self::encounters($engine->generate())],
            'record' => ['matches' => self::encounters($engine->record($step['match'] ?? '', self::toResult($step)))],
            'withdraw' => ['matches' => self::encounters($engine->withdraw($step['entry'] ?? ''))],
            'standings' => ['groups' => array_map(static fn (GroupStanding $group): array => $group->toArray(), $engine->standings())],
            'is_complete' => ['complete' => $engine->isComplete()],
            'qualifiers' => ['entries' => $engine->qualifiers(QualificationRule::fromArray($step['rule'] ?? []))],
            default => self::fail('Opération inconnue : '.$step['op']),
        };
    }

    /**
     * @param Step         $step
     * @param list<string> $entries
     *
     * @return array<string, mixed>
     */
    protected static function ladderStep(Ladder $ladder, array $step, array $entries): array
    {
        if ('standings' === $step['op']) {
            $joined = array_fill_keys($entries, new \DateTimeImmutable($step['joined_at'] ?? ''));
            $standing = $ladder->standings(new \DateTimeImmutable($step['as_of'] ?? ''), $joined);

            return [
                'rows' => array_map(static fn (int $i, LadderRow $row): array => ['rank' => $i + 1] + $row->toArray(), array_keys($standing->rows), $standing->rows),
                'inactive' => array_map(static fn (LadderRow $row): string => $row->entry, $standing->inactive),
            ];
        }
        if ('is_complete' === $step['op']) {
            return ['complete' => $ladder->isComplete()];
        }
        if ('generate' === $step['op']) {
            return ['matches' => []];
        }
        self::assertSame('record', $step['op']);
        [$a, $b] = $step['entries'] ?? ['', ''];
        $duel = ($step['cancelled'] ?? false) ? null : new Duel($a, $b, self::toResult($step), new \DateTimeImmutable($step['completed_at'] ?? ''));

        return ['ratings' => array_map(static fn (LadderRow $row): int => $row->rating, $ladder->record($step['match'] ?? '', $duel))];
    }

    /** @param Step $step */
    protected static function toResult(array $step): Result
    {
        $result = $step['result'] ?? [];

        return isset($result['games']) ? Result::played($result['games']) : Result::forfeit($result['forfeit'] ?? []);
    }

    /**
     * @param array<string, mixed>             $expected
     * @param \Closure(): array<string, mixed> $operation
     */
    protected static function assertExpected(array $expected, \Closure $operation, int $step): void
    {
        try {
            $actual = $operation();
        } catch (EngineException $error) {
            $actual = ['error' => $error->error->value];
        }
        self::assertSame(self::normalize($expected), self::normalize($actual), "étape $step");
    }

    /** L'ordre des clés d'un objet n'a pas de sens ; celui d'une liste en a un. */
    protected static function normalize(mixed $value): mixed
    {
        if (!\is_array($value)) {
            return $value;
        }
        if (!array_is_list($value)) {
            ksort($value);
        }

        return array_map(self::normalize(...), $value);
    }
}
