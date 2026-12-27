<?php

declare(strict_types=1);

namespace App\Api;

use App\Engine\StageConfig;
use App\Engine\StageType;
use App\Fields;
use App\Json;
use App\Tournament\Rules;

/** Représentations du contrat partagées par plusieurs ressources. */
final class View
{
    public const string STAGE = 'SELECT s.*, (SELECT count(*) FROM stage_entries e WHERE e.stage_id = s.id) AS entry_count FROM stages s';

    /** @return array<string, mixed> */
    public static function stage(Fields $row, Fields $ruleset): array
    {
        $type = StageType::from($row->string('type'));
        $config = StageConfig::complete($type, $row->json('config')->values, Rules::engine($ruleset));
        if (StageType::Swiss === $type && !isset($config['rounds']) && !isset($config['wins_to_advance']) && 'pending' !== $row->string('state')) {
            // L'effectif fixe le nombre de tours à la génération.
            $config['rounds'] = (int) ceil(log(max(2, $row->int('entry_count')), 2));
        }

        return [
            'id' => $row->string('id'),
            'tournament_id' => $row->string('tournament_id'),
            'position' => $row->int('position'),
            'name' => $row->string('name'),
            'type' => $type->value,
            'config' => Json::config($config),
            'qualification' => null === $row->optionalString('qualification') ? null : $row->json('qualification')->values,
            'state' => $row->string('state'),
            'version' => $row->int('version'),
        ];
    }

    /** @return array<string, mixed> */
    public static function account(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'email' => $row->optionalString('email'),
            'locale' => $row->string('locale'),
            'global_role' => $row->optionalString('global_role'),
            'status' => $row->string('status'),
            'suspension_reason' => $row->optionalString('suspension_reason'),
            'created_at' => $row->time('created_at'),
        ];
    }

    /** @return array<string, mixed> */
    public static function player(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'handle' => $row->string('handle'),
            'country' => $row->optionalString('country'),
            'game_accounts' => (object) $row->json('game_accounts')->values,
            'has_account' => null !== $row->optionalString('account_id'),
        ];
    }
}
