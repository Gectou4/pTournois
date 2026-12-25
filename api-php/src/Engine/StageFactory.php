<?php

declare(strict_types=1);

namespace App\Engine;

final class StageFactory
{
    /**
     * @param array<array-key, mixed> $config
     * @param list<string>            $entries participants, par seed
     */
    public static function create(StageType $type, array $config, array $entries, Ruleset $ruleset): StageEngine
    {
        $options = new Options($config);

        return match ($type) {
            StageType::RoundRobin => new RoundRobin($options, $entries, $ruleset),
            StageType::SingleElimination => new SingleElimination($options, $entries, $ruleset),
            StageType::DoubleElimination => new DoubleElimination($options, $entries, $ruleset),
            StageType::Swiss => new Swiss($options, $entries, $ruleset),
            StageType::FfaPoints => new FfaPoints($options, $entries, $ruleset),
            StageType::Ladder => throw new \LogicException('Le ladder se crée avec la classe Ladder.'),
        };
    }
}
