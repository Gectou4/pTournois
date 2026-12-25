<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Delete;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Post;
use ApiPlatform\Metadata\Put;
use App\Auth\Role;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Problem;
use App\Http\Reply;
use App\Json;
use App\Tournament\Rules;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new GetCollection('/presets', name: 'listPresets'),
    new Post('/presets', name: 'createPreset'),
    new Get('/presets/{preset_id}', name: 'getPreset'),
    new Put('/presets/{preset_id}', name: 'replacePreset'),
    new Delete('/presets/{preset_id}', name: 'deletePreset'),
])]
final class Presets extends Endpoints
{
    public function __construct(private readonly Db $db, private readonly Rules $rules)
    {
    }

    public function listPresets(Call $call): Response
    {
        $rows = $this->db->all(
            'SELECT * FROM presets WHERE CAST(:game AS uuid) IS NULL OR game_id IS NULL OR game_id = CAST(:game AS uuid) ORDER BY lower(name), id',
            ['game' => $call->text('game_id')],
        );

        return Reply::ok(['items' => array_map(self::view(...), $rows)]);
    }

    public function createPreset(Call $call): Response
    {
        $call->requireRole(Role::Admin);
        $columns = $this->columns($call->body());
        $id = Db::id();
        $this->db->insert('presets', ['id' => $id] + $columns);

        return Reply::created($this->read($id), '/presets/'.$id);
    }

    public function getPreset(Call $call): Response
    {
        return Reply::ok($this->read($call->id('preset_id')));
    }

    public function replacePreset(Call $call): Response
    {
        $call->requireRole(Role::Admin);
        $id = $call->id('preset_id');
        $this->read($id);
        $this->db->update('presets', $this->columns($call->body()), ['id' => $id]);

        return Reply::ok($this->read($id));
    }

    public function deletePreset(Call $call): Response
    {
        $call->requireRole(Role::Admin);

        return 0 < $this->db->run('DELETE FROM presets WHERE id = :id', ['id' => $call->id('preset_id')]) ? Reply::none() : throw Problem::notFound();
    }

    /** @return array<string, string|null> */
    private function columns(Fields $input): array
    {
        $game = $input->optionalString('game_id');
        if (null !== $game && null === $this->db->one('SELECT 1 FROM games WHERE id = :id', ['id' => $game])) {
            throw Problem::field('/game_id', 'Jeu inconnu.');
        }
        $ruleset = $input->child('ruleset');
        $stages = $input->children('stages');
        $this->rules->checkRuleset($ruleset, $input->string('participation'), $game);
        Rules::checkStages($stages, $ruleset);

        return [
            'game_id' => $game,
            'name' => $input->string('name'),
            'participation' => $input->string('participation'),
            'ruleset' => Json::object($ruleset->values),
            'stages' => Json::list(array_map(Json::stage(...), $stages)),
        ];
    }

    /** @return array<string, mixed> */
    private function read(string $id): array
    {
        return self::view($this->db->one('SELECT * FROM presets WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound());
    }

    /** @return array<string, mixed> */
    private static function view(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'game_id' => $row->optionalString('game_id'),
            'name' => $row->string('name'),
            'participation' => $row->string('participation'),
            'ruleset' => $row->json('ruleset')->values,
            'stages' => array_map(Json::stage(...), new Fields(['stages' => $row->json('stages')->values])->children('stages')),
        ];
    }
}
