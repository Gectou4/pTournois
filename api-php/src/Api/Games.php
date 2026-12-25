<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Post;
use ApiPlatform\Metadata\Put;
use App\Auth\Role;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new GetCollection('/games', name: 'listGames'),
    new Post('/games', name: 'createGame'),
    new Get('/games/{game_id}', name: 'getGame'),
    new Put('/games/{game_id}', name: 'replaceGame'),
])]
final class Games extends Endpoints
{
    private const string USED_MAP = <<<'SQL'
        EXISTS (SELECT 1 FROM match_games WHERE map_id = i.id) OR EXISTS (SELECT 1 FROM match_vetoes WHERE map_id = i.id)
        OR EXISTS (SELECT 1 FROM score_reports WHERE games @> jsonb_build_array(jsonb_build_object('map_id', i.id)))
        OR EXISTS (SELECT 1 FROM tournaments WHERE ruleset->'map_pool' @> to_jsonb(i.id))
        OR EXISTS (SELECT 1 FROM presets WHERE ruleset->'map_pool' @> to_jsonb(i.id))
        SQL;
    private const string USED_OPTION = <<<'SQL'
        EXISTS (SELECT 1 FROM game_results WHERE option_id = i.id)
        OR EXISTS (SELECT 1 FROM score_reports WHERE games @> jsonb_build_array(jsonb_build_object('option_ids', jsonb_build_array(i.id))))
        SQL;

    public function __construct(private readonly Db $db)
    {
    }

    public function listGames(Call $call): Response
    {
        $rows = $this->db->all(
            'SELECT *, lower(name) AS sort FROM games
             WHERE (CAST(:q AS text) IS NULL OR name ILIKE :q)
               AND (CAST(:sort AS text) IS NULL OR (lower(name), id) > (:sort, CAST(:id AS uuid)))
             ORDER BY lower(name), id LIMIT :rows',
            ['q' => $call->search(), 'rows' => $call->limit() + 1, ...Page::after($call, ['sort', 'id'])],
        );

        return Reply::ok(Page::of($rows, $call->limit(), self::summary(...), ['sort', 'id']));
    }

    public function createGame(Call $call): Response
    {
        $call->requireRole(Role::Admin);
        $input = $call->body();
        self::checkNames($input);
        $id = Db::id();
        $this->db->atomic(function () use ($input, $id): void {
            $this->db->insert('games', [
                'id' => $id,
                'name' => $input->string('name'),
                'abbreviation' => $input->optionalString('abbreviation') ?? '',
            ]);
            foreach ($input->strings('maps') as $name) {
                $this->db->insert('game_maps', ['id' => Db::id(), 'game_id' => $id, 'name' => $name]);
            }
            foreach ($input->children('options') as $option) {
                $this->db->insert('game_options', [
                    'id' => Db::id(), 'game_id' => $id, 'kind' => $option->string('kind'), 'name' => $option->string('name'),
                ]);
            }
        });

        return Reply::created($this->detail($id), '/games/'.$id);
    }

    public function getGame(Call $call): Response
    {
        return Reply::ok($this->detail($call->id('game_id')));
    }

    public function replaceGame(Call $call): Response
    {
        $call->requireRole(Role::Admin);
        $id = $call->id('game_id');
        $this->db->atomic(function () use ($call, $id): void {
            $this->db->one('SELECT 1 FROM games WHERE id = :id FOR UPDATE', ['id' => $id]) ?? throw Problem::notFound();
            $input = $call->body();
            self::checkNames($input);
            $this->db->update('games', ['name' => $input->string('name'), 'abbreviation' => $input->optionalString('abbreviation') ?? ''], ['id' => $id]);
            $this->replaceItems('game_maps', $id, self::USED_MAP, array_map(static fn (string $name): array => ['name' => $name], $input->strings('maps')));
            $this->replaceItems('game_options', $id, self::USED_OPTION, array_map(
                static fn (Fields $option): array => ['kind' => $option->string('kind'), 'name' => $option->string('name')],
                $input->children('options'),
            ));
        });

        return Reply::ok($this->detail($id));
    }

    /**
     * Fait correspondre les éléments par nom ; un absent est supprimé, ou archivé s'il a servi.
     *
     * @param string                                   $used   condition SQL sur `i.id`
     * @param list<array{name: string, kind?: string}> $wanted
     */
    private function replaceItems(string $table, string $game, string $used, array $wanted): void
    {
        $key = static fn (string $kind, string $name): string => $kind.' '.mb_strtolower($name);
        $existing = [];
        foreach ($this->db->all("SELECT * FROM $table WHERE game_id = :game", ['game' => $game]) as $row) {
            $existing[$key($row->optionalString('kind') ?? '', $row->string('name'))] = $row->string('id');
        }
        foreach ($wanted as $item) {
            $name = $key($item['kind'] ?? '', $item['name']);
            if (isset($existing[$name])) {
                $this->db->update($table, ['name' => $item['name'], 'archived' => false], ['id' => $existing[$name]]);
                unset($existing[$name]);
            } else {
                $this->db->insert($table, ['id' => Db::id(), 'game_id' => $game, ...$item]);
            }
        }
        foreach ($existing as $id) {
            if (0 === $this->db->run("DELETE FROM $table i WHERE i.id = :id AND NOT ($used)", ['id' => $id])) {
                $this->db->update($table, ['archived' => true], ['id' => $id]);
            }
        }
    }

    /** @return array<string, mixed> */
    public static function summary(Fields $row): array
    {
        return ['id' => $row->string('id'), 'name' => $row->string('name'), 'abbreviation' => $row->string('abbreviation')];
    }

    /** @return array<string, mixed> */
    private function detail(string $id): array
    {
        $game = $this->db->one('SELECT * FROM games WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound();
        $item = static fn (Fields $row): array => ['id' => $row->string('id'), 'name' => $row->string('name'), 'archived' => $row->bool('archived')];

        return [
            ...self::summary($game),
            'maps' => array_map($item, $this->db->all('SELECT * FROM game_maps WHERE game_id = :id ORDER BY lower(name)', ['id' => $id])),
            'options' => array_map(
                static fn (Fields $row): array => [...$item($row), 'kind' => $row->string('kind')],
                $this->db->all('SELECT * FROM game_options WHERE game_id = :id ORDER BY kind, lower(name)', ['id' => $id]),
            ),
        ];
    }

    /** Les noms sont uniques sans tenir compte de la casse, comme dans la base. */
    private static function checkNames(Fields $input): void
    {
        $seen = [];
        foreach ($input->strings('maps') as $i => $name) {
            $seen['map '.mb_strtolower($name)][] = "/maps/$i";
        }
        foreach ($input->children('options') as $i => $option) {
            $seen[$option->string('kind').' '.mb_strtolower($option->string('name'))][] = "/options/$i";
        }
        foreach ($seen as $pointers) {
            if (isset($pointers[1])) {
                throw Problem::field($pointers[1], 'Élément en double.');
            }
        }
    }
}
