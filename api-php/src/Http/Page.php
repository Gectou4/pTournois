<?php

declare(strict_types=1);

namespace App\Http;

use App\Fields;

/** Pagination par curseur : la requête demande `limit + 1` lignes, la dernière clé rendue sert de curseur. */
final class Page
{
    /**
     * @param list<Fields>                           $rows
     * @param \Closure(Fields): array<string, mixed> $view
     * @param list<string>                           $keys colonnes du tri
     *
     * @return array<string, mixed>
     */
    public static function of(array $rows, int $limit, \Closure $view, array $keys): array
    {
        $page = \array_slice($rows, 0, $limit);
        $last = array_last($page);

        return [
            'items' => array_map($view, $page),
            'next_cursor' => null === $last || \count($rows) <= $limit ? null : self::encode(array_map($last->string(...), $keys)),
        ];
    }

    /**
     * @param list<string> $keys
     *
     * @return array<string, string|null>
     */
    public static function after(Call $call, array $keys): array
    {
        $cursor = $call->text('cursor');
        if (null === $cursor) {
            return array_fill_keys($keys, null);
        }
        $values = json_decode((string) base64_decode(strtr($cursor, '-_', '+/'), true), true);
        if (!\is_array($values) || !array_is_list($values) || \count($values) !== \count($keys) || !array_all($values, static fn (mixed $value): bool => \is_string($value))) {
            throw Problem::field('/cursor', 'Curseur illisible.');
        }

        /** @var list<string> $values */
        return array_combine($keys, $values);
    }

    /** @param list<string> $values */
    private static function encode(array $values): string
    {
        return rtrim(strtr(base64_encode(json_encode($values, Reply::JSON)), '+/', '-_'), '=');
    }
}
