<?php

declare(strict_types=1);

namespace App;

use App\Http\Reply;

/** Écriture en JSON. Un objet vide lu en tableau PHP doit redevenir `{}`, et non `[]`. */
final class Json
{
    /** @param array<array-key, mixed> $object objet JSON, même vide */
    public static function object(array $object): string
    {
        return json_encode((object) $object, Reply::JSON);
    }

    /** @param list<mixed> $list */
    public static function list(array $list): string
    {
        return json_encode($list, Reply::JSON);
    }

    /**
     * Configuration d'une étape : `rounds` est une liste d'objets en FFA, un nombre en suisse.
     *
     * @param array<array-key, mixed> $config
     */
    public static function config(array $config): object
    {
        if (\is_array($config['rounds'] ?? null)) {
            $config['rounds'] = array_map(static fn (mixed $round): object => (object) $round, $config['rounds']);
        }

        return (object) $config;
    }

    /**
     * Étape d'un préréglage.
     *
     * @return array<array-key, mixed>
     */
    public static function stage(Fields $stage): array
    {
        return ($stage->has('config') ? ['config' => self::config($stage->array('config'))] : []) + $stage->values;
    }
}
