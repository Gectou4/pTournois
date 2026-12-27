<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Patch;
use ApiPlatform\Metadata\Post;
use App\Auth\Role;
use App\Db\Db;
use App\Http\Call;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use App\Json;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new GetCollection('/players', name: 'listPlayers'),
    new Post('/players', name: 'createPlayer'),
    new Get('/players/{player_id}', name: 'getPlayer'),
    new Patch('/players/{player_id}', name: 'updatePlayer'),
])]
final class Players extends Endpoints
{
    public function __construct(private readonly Db $db)
    {
    }

    public function listPlayers(Call $call): Response
    {
        $rows = $this->db->all(
            'SELECT *, lower(handle) AS sort FROM players
             WHERE (CAST(:q AS text) IS NULL OR handle ILIKE :q)
               AND (CAST(:sort AS text) IS NULL OR (lower(handle), id) > (:sort, CAST(:id AS uuid)))
             ORDER BY lower(handle), id LIMIT :rows',
            ['q' => $call->search(), 'rows' => $call->limit() + 1, ...Page::after($call, ['sort', 'id'])],
        );

        return Reply::ok(Page::of($rows, $call->limit(), View::player(...), ['sort', 'id']));
    }

    public function createPlayer(Call $call): Response
    {
        $call->requireRole(Role::TournamentAdmin, Role::CommunityManager);
        $input = $call->body();
        $id = Db::id();
        $this->db->insert('players', [
            'id' => $id,
            'handle' => $input->string('handle'),
            'country' => $input->optionalString('country'),
            'game_accounts' => Json::object($input->array('game_accounts')),
        ]);

        return Reply::created($this->read($id), '/players/'.$id);
    }

    public function getPlayer(Call $call): Response
    {
        return Reply::ok($this->read($call->id('player_id')));
    }

    public function updatePlayer(Call $call): Response
    {
        $id = $call->id('player_id');
        $this->db->atomic(function () use ($call, $id): void {
            $row = $this->db->one('SELECT * FROM players WHERE id = :id FOR UPDATE', ['id' => $id]) ?? throw Problem::notFound();
            if ($call->me()->player !== $id) {
                $call->requireRole(Role::CommunityManager);
            }
            $input = $call->body();
            $columns = [];
            foreach (['handle', 'country'] as $name) {
                if ($input->has($name)) {
                    $columns[$name] = $input->optionalString($name);
                }
            }
            if ($input->has('game_accounts')) {
                $columns['game_accounts'] = Json::object(array_replace($row->json('game_accounts')->values, $input->array('game_accounts')));
            }
            $this->db->update('players', $columns, ['id' => $id]);
        });

        return Reply::ok($this->read($id));
    }

    /** @return array<string, mixed> */
    private function read(string $id): array
    {
        return View::player($this->db->one('SELECT * FROM players WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound());
    }
}
