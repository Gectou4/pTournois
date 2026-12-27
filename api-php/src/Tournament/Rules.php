<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Engine\Decision;
use App\Engine\ResultUnit;
use App\Engine\Ruleset;
use App\Engine\StageConfig;
use App\Engine\StageType;
use App\Fields;
use App\Http\Problem;

/** Cohérence du ruleset et de la suite d'étapes, au-delà de la forme décrite par le contrat. */
final readonly class Rules
{
    public function __construct(private Db $db)
    {
    }

    public static function engine(Fields $ruleset): Ruleset
    {
        return new Ruleset(
            Decision::from($ruleset->string('decision')),
            ResultUnit::from($ruleset->string('result_unit')),
            $ruleset->int('best_of'),
        );
    }

    public function checkRuleset(Fields $ruleset, string $participation, ?string $game): void
    {
        if ('solo' === $participation && 1 !== $ruleset->int('roster_size')) {
            throw Problem::field('/ruleset/roster_size', 'Un participant solo ne compte qu\'un joueur.');
        }
        foreach ($ruleset->strings('map_pool') as $i => $map) {
            if (null === $this->db->one('SELECT 1 FROM game_maps WHERE id = :id AND game_id = :game', ['id' => $map, 'game' => $game])) {
                throw Problem::field("/ruleset/map_pool/$i", 'Carte absente de ce jeu.');
            }
        }
    }

    /** @param list<Fields> $stages étapes dans l'ordre, avec `type`, `config` et `qualification` */
    public static function checkStages(array $stages, Fields $ruleset): void
    {
        foreach ($stages as $i => $stage) {
            self::checkStage($stage, $ruleset, $i === \count($stages) - 1, "/stages/$i");
        }
    }

    /** @param bool|null $last dernière étape ? null : pas encore décidé, tant que les étapes se préparent une à une */
    public static function checkStage(Fields $stage, Fields $ruleset, ?bool $last, string $pointer): void
    {
        $type = StageType::from($stage->string('type'));
        $config = StageConfig::complete($type, $stage->array('config'), self::engine($ruleset));
        if (('duel' !== $ruleset->string('structure')) !== (StageType::FfaPoints === $type)) {
            throw Problem::field("$pointer/type", 'Format incompatible avec la structure des rencontres.');
        }
        self::checkQualification($stage->array('qualification'), $type, $config, $last, "$pointer/qualification");
    }

    /** @param list<Fields> $rows lignes de la table `stages`, dans l'ordre */
    public static function checkStored(array $rows, Fields $ruleset): void
    {
        self::checkStages(array_map(
            static fn (Fields $row): Fields => new Fields([
                'type' => $row->string('type'),
                'config' => $row->json('config')->values,
                'qualification' => null === $row->optionalString('qualification') ? [] : $row->json('qualification')->values,
            ]),
            $rows,
        ), $ruleset);
    }

    /**
     * @param array<array-key, mixed> $rule
     * @param array<array-key, mixed> $config
     */
    private static function checkQualification(array $rule, StageType $type, array $config, ?bool $last, string $pointer): void
    {
        if (null !== $last && $last !== ([] === $rule)) {
            throw Problem::field($pointer, $last ? 'La dernière étape ne qualifie personne.' : 'Règle de qualification obligatoire avant une autre étape.');
        }
        if (isset($rule['all_advanced']) && !isset($config['wins_to_advance'])) {
            throw Problem::field($pointer.'/all_advanced', 'Réservé à un suisse avec seuils.');
        }
        if (StageType::RoundRobin === $type && ($rule['best_next'] ?? 0) > ($config['groups'] ?? 1)) {
            throw Problem::field($pointer.'/best_next', 'Pas plus que le nombre de poules.');
        }
        if (0 !== ($rule['best_next'] ?? 0) && StageType::RoundRobin !== $type) {
            throw Problem::field($pointer.'/best_next', 'Réservé aux poules.');
        }
    }
}
