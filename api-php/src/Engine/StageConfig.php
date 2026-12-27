<?php

declare(strict_types=1);

namespace App\Engine;

/** Configuration d'une étape avant que son effectif soit connu : contrôle et valeurs par défaut. */
final class StageConfig
{
    /**
     * @param array<array-key, mixed> $config
     *
     * @return array<array-key, mixed> configuration complète
     */
    public static function complete(StageType $type, array $config, Ruleset $ruleset): array
    {
        $options = new Options($config);
        $bestOf = $options->int('best_of', $ruleset->bestOf);
        self::check($type, $options, $bestOf, $ruleset);

        if (StageType::FfaPoints === $type && \is_array($config['rounds'] ?? null)) {
            $config['rounds'] = array_map(static fn (mixed $round): array => (\is_array($round) ? $round : []) + ['games' => 1, 'best_next' => 0], $config['rounds']);
        }

        return $config + match ($type) {
            StageType::RoundRobin => [
                'groups' => 1,
                'legs' => 1,
                'best_of' => $bestOf,
                'points' => RoundRobin::POINTS,
                'tie_breakers' => RoundRobin::TIE_BREAKERS,
                'on_withdrawal' => 'forfeit_remaining',
            ],
            StageType::SingleElimination => ['best_of' => $bestOf, 'best_of_overrides' => [], 'third_place_match' => false, 'stop_at' => 1],
            StageType::DoubleElimination => ['best_of' => $bestOf, 'best_of_overrides' => [], 'grand_final' => 'single', 'losers_from_round' => 1],
            StageType::Swiss => [
                'first_round' => 'slide',
                'points' => Swiss::POINTS,
                'best_of' => $bestOf,
                ...$options->has('wins_to_advance') ? ['best_of_decisive' => $bestOf] : [],
                'tie_breakers' => Swiss::TIE_BREAKERS,
            ],
            StageType::FfaPoints => ['carry_points' => false, 'tie_breakers' => FfaPoints::TIE_BREAKERS],
            StageType::Ladder => [
                'rating_system' => 'elo',
                'initial_rating' => 1000,
                'k_factor' => 32,
                'max_diff' => 400,
                'max_open_challenges' => 3,
                'max_rating_gap' => null,
                'challenge_expiry_hours' => 72,
                'rematch_cooldown_hours' => 24,
                'inactivity_days' => 30,
            ],
        };
    }

    private static function check(StageType $type, Options $options, int $bestOf, Ruleset $ruleset): void
    {
        $tieBreakers = $options->has('tie_breakers') ? $options->strings('tie_breakers') : [];
        $series = [$bestOf];
        switch ($type) {
            case StageType::RoundRobin:
                self::unless([] === array_diff($tieBreakers, RoundRobin::ALLOWED_TIE_BREAKERS));

                return;
            case StageType::Swiss:
                self::unless([] === array_diff($tieBreakers, Swiss::ALLOWED_TIE_BREAKERS));
                Swiss::checkThresholds($options);
                if (!$options->has('wins_to_advance')) {
                    return;
                }
                $series[] = $options->int('best_of_decisive', $bestOf);
                break;
            case StageType::SingleElimination:
                self::unless(!$options->bool('third_place_match') || 1 === $options->int('stop_at', 1));
                // no break
            case StageType::DoubleElimination:
                foreach ($options->children('best_of_overrides') as $override) {
                    $series[] = $override->int('best_of', $bestOf);
                }
                break;
            case StageType::FfaPoints:
                FfaPoints::check($options);

                return;
            case StageType::Ladder:
                return;
        }
        // Sans nul possible, une série au nombre de manches pair peut rester sans vainqueur.
        self::unless(
            (StageType::Swiss !== $type && Decision::Games !== $ruleset->decision)
            || array_all($series, static fn (int $length): bool => 1 === $length % 2),
        );
    }

    private static function unless(bool $condition): void
    {
        EngineException::unless($condition, ErrorCode::InvalidConfig);
    }
}
