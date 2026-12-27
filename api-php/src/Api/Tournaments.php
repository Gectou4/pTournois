<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Delete;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Patch;
use ApiPlatform\Metadata\Post;
use ApiPlatform\Metadata\Put;
use App\Auth\Role;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Contract;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use App\Json;
use App\Tournament\Access;
use App\Tournament\Lifecycle;
use App\Tournament\Rules;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\String\Slugger\AsciiSlugger;

#[ApiResource(operations: [
    new GetCollection('/tournaments', name: 'listTournaments'),
    new Post('/tournaments', name: 'createTournament'),
    new Get('/tournaments/{tournament_id}', name: 'getTournament'),
    new Patch('/tournaments/{tournament_id}', name: 'updateTournament'),
    new Delete('/tournaments/{tournament_id}', name: 'deleteTournament'),
    new Post('/tournaments/{tournament_id}/transitions', name: 'transitionTournament'),
    new GetCollection('/tournaments/{tournament_id}/staff', name: 'listStaff'),
    new Put('/tournaments/{tournament_id}/staff/{account_id}', name: 'setStaff'),
    new Delete('/tournaments/{tournament_id}/staff/{account_id}', name: 'removeStaff'),
])]
final class Tournaments extends Endpoints
{
    private const string STAFF = 'SELECT s.*, p.id AS player_id, p.handle FROM tournament_staff s LEFT JOIN players p ON p.account_id = s.account_id';
    private const array STARTED = ['in_progress', 'completed', 'cancelled'];
    private const string TOURNAMENT = <<<'SQL'
        SELECT t.*, g.name AS game_name, g.abbreviation AS game_abbreviation,
               (SELECT count(*) FROM entries e WHERE e.tournament_id = t.id
                AND e.state IN ('accepted', 'checked_in', 'active', 'eliminated', 'finished')) AS entry_count
        FROM tournaments t JOIN games g ON g.id = t.game_id
        SQL;

    public function __construct(
        private readonly Db $db,
        private readonly Access $access,
        private readonly Rules $rules,
        private readonly Contract $contract,
        private readonly Lifecycle $lifecycle,
    ) {
    }

    public function listTournaments(Call $call): Response
    {
        $rows = $this->db->all(
            self::TOURNAMENT."
             WHERE (t.state <> 'draft' OR :all OR EXISTS (
                    SELECT 1 FROM tournament_staff s WHERE s.tournament_id = t.id AND s.account_id = CAST(:me AS uuid)))
               AND (CAST(:q AS text) IS NULL OR t.name ILIKE :q)
               AND (CAST(:state AS text) IS NULL OR t.state = :state)
               AND (CAST(:game AS uuid) IS NULL OR t.game_id = CAST(:game AS uuid))
               AND (CAST(:created_at AS timestamptz) IS NULL
                    OR (t.created_at, t.id) < (CAST(:created_at AS timestamptz), CAST(:id AS uuid)))
             ORDER BY t.created_at DESC, t.id DESC LIMIT :rows",
            [
                'all' => true === $call->identity?->is(Role::TournamentAdmin),
                'me' => $call->identity?->account,
                'q' => $call->search(),
                'state' => $call->text('state'),
                'game' => $call->text('game_id'),
                'rows' => $call->limit() + 1,
                ...Page::after($call, ['created_at', 'id']),
            ],
        );

        return Reply::ok(Page::of($rows, $call->limit(), self::summary(...), ['created_at', 'id']));
    }

    public function createTournament(Call $call): Response
    {
        $account = $call->me()->account;
        $input = $this->withPreset($call->body());
        $game = $this->checkGame($input->string('game_id'));
        $ruleset = $input->child('ruleset');
        $stages = $input->children('stages');
        $this->rules->checkRuleset($ruleset, $input->string('participation'), $game);
        Rules::checkStages($stages, $ruleset);
        $columns = ['slug' => $input->optionalString('slug') ?? $this->slug($input->string('name'))] + self::columns($input);
        self::checkCheckIn($input);

        $id = Db::id();
        $this->db->atomic(function () use ($id, $account, $columns, $stages): void {
            $this->db->insert('tournaments', ['id' => $id] + $columns);
            $this->db->insert('tournament_staff', ['tournament_id' => $id, 'account_id' => $account, 'role' => 'owner']);
            foreach ($stages as $i => $stage) {
                $qualification = $stage->array('qualification');
                $this->db->insert('stages', [
                    'id' => Db::id(),
                    'tournament_id' => $id,
                    'position' => $i + 1,
                    'name' => $stage->string('name'),
                    'type' => $stage->string('type'),
                    'config' => Json::object((array) Json::config($stage->array('config'))),
                    'qualification' => [] === $qualification ? null : Json::object($qualification),
                ]);
            }
        });

        return Reply::created($this->detail($id), '/tournaments/'.$id);
    }

    public function getTournament(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $this->access->read($call, $id);

        return Reply::ok($this->detail($id));
    }

    public function updateTournament(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $this->db->atomic(function () use ($call, $id): void {
            $row = $this->access->write($call, $id, Access::ORGANIZER);
            $input = $call->body();
            $call->checkVersion($row->int('version'));
            $this->checkRules($id, $row, $input);
            $capacity = $input->optionalInt('capacity');
            if (null !== $capacity && $capacity < $this->read($id)->int('entry_count')) {
                throw Problem::field('/capacity', 'Capacité inférieure au nombre de participants acceptés.');
            }
            self::checkCheckIn($input);
            $columns = self::columns($input);
            if ($input->has('ruleset')) {
                $columns['ruleset'] = Json::object(self::merged($row, $input)->values);
            }
            $this->db->update('tournaments', $columns, ['id' => $id]);
        });

        return Reply::ok($this->detail($id));
    }

    public function deleteTournament(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $this->db->atomic(function () use ($call, $id): void {
            $row = $this->access->write($call, $id, Access::OWNER);
            if ('draft' !== $row->string('state')) {
                throw Problem::conflict('tournament-locked', 'Seul un brouillon se supprime.');
            }
            $this->db->run('DELETE FROM tournaments WHERE id = :id', ['id' => $id]);
        });

        return Reply::none();
    }

    public function transitionTournament(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $this->db->atomic(function () use ($call, $id): void {
            $row = $this->access->write($call, $id, Access::ORGANIZER);
            $input = $call->body();
            $this->lifecycle->move($row, $input->string('to'), $input->optionalString('reason'));
        });

        return Reply::ok($this->detail($id));
    }

    public function listStaff(Call $call): Response
    {
        $id = $call->id('tournament_id');
        $row = $this->access->read($call, $id);
        if (!Access::has($call, $row, Access::REFEREE)) {
            throw Problem::forbidden();
        }

        return Reply::ok(['items' => array_map(self::staff(...), $this->db->all(
            self::STAFF." WHERE s.tournament_id = :id ORDER BY array_position(ARRAY['owner', 'organizer', 'referee'], s.role), s.account_id",
            ['id' => $id],
        ))]);
    }

    public function setStaff(Call $call): Response
    {
        $key = ['tournament_id' => $call->id('tournament_id'), 'account_id' => $call->id('account_id')];
        $this->db->atomic(function () use ($call, $key): void {
            $this->access->write($call, $key['tournament_id'], Access::OWNER);
            $role = $call->body()->string('role');
            $this->db->one("SELECT 1 FROM accounts WHERE id = :id AND status = 'active'", ['id' => $key['account_id']]) ?? throw Problem::notFound();
            $current = $this->db->one('SELECT role FROM tournament_staff WHERE tournament_id = :tournament_id AND account_id = :account_id', $key)?->string('role');
            if ('owner' === $current && 'owner' !== $role) {
                throw Problem::conflict('owner-cannot-leave');
            }
            if ('owner' === $role) {
                $this->db->run("UPDATE tournament_staff SET role = 'organizer' WHERE tournament_id = :id AND role = 'owner'", ['id' => $key['tournament_id']]);
            }
            $this->db->run(
                'INSERT INTO tournament_staff (tournament_id, account_id, role) VALUES (:tournament_id, :account_id, :role)
                 ON CONFLICT (tournament_id, account_id) DO UPDATE SET role = excluded.role',
                $key + ['role' => $role],
            );
        });

        return Reply::ok(self::staff($this->db->one(
            self::STAFF.' WHERE s.tournament_id = :tournament_id AND s.account_id = :account_id',
            $key,
        ) ?? throw Problem::notFound()));
    }

    public function removeStaff(Call $call): Response
    {
        $key = ['tournament_id' => $call->id('tournament_id'), 'account_id' => $call->id('account_id')];
        $this->db->atomic(function () use ($call, $key): void {
            // Chacun peut renoncer à son propre rôle.
            $this->access->write($call, $key['tournament_id'], $call->me()->account === $key['account_id'] ? Access::REFEREE : Access::OWNER);
            $row = $this->db->one('SELECT role FROM tournament_staff WHERE tournament_id = :tournament_id AND account_id = :account_id', $key) ?? throw Problem::notFound();
            if ('owner' === $row->string('role')) {
                throw Problem::conflict('owner-cannot-leave');
            }
            $this->db->run('DELETE FROM tournament_staff WHERE tournament_id = :tournament_id AND account_id = :account_id', $key);
        });

        return Reply::none();
    }

    /** @return array<string, mixed> */
    private static function staff(Fields $row): array
    {
        $player = $row->optionalString('player_id');

        return [
            'account_id' => $row->string('account_id'),
            'player' => null === $player ? null : ['id' => $player, 'handle' => $row->string('handle')],
            'role' => $row->string('role'),
        ];
    }

    /** Le jeu, la participation et le ruleset se figent au démarrage, et la participation dès la première inscription. */
    private function checkRules(string $id, Fields $row, Fields $input): void
    {
        $changed = array_filter(['game_id', 'participation', 'ruleset'], $input->has(...));
        if ([] === $changed) {
            return;
        }
        if (\in_array($row->string('state'), self::STARTED, true)) {
            throw Problem::conflict('tournament-locked');
        }
        $participation = $input->optionalString('participation') ?? $row->string('participation');
        if ($participation !== $row->string('participation') && null !== $this->db->one('SELECT 1 FROM entries WHERE tournament_id = :id LIMIT 1', ['id' => $id])) {
            throw Problem::conflict('tournament-locked', 'Des participants sont déjà inscrits.');
        }
        $game = $this->checkGame($input->optionalString('game_id') ?? $row->string('game_id'));
        $ruleset = self::merged($row, $input);
        $this->contract->checkSchema('Ruleset', json_decode(Json::object($ruleset->values), false, 512, \JSON_THROW_ON_ERROR), '/ruleset');
        $this->rules->checkRuleset($ruleset, $participation, $game);
        Rules::checkStored($this->stages($id), $ruleset);
    }

    /** Ruleset après application du JSON Merge Patch (RFC 7396) : `null` retire un réglage. */
    private static function merged(Fields $row, Fields $input): Fields
    {
        return new Fields(array_filter(
            array_replace($row->json('ruleset')->values, $input->array('ruleset')),
            static fn (mixed $value): bool => null !== $value,
        ));
    }

    private static function checkCheckIn(Fields $input): void
    {
        $checkIn = $input->child('check_in');
        if ([] !== $checkIn->values && new \DateTimeImmutable($checkIn->string('opens_at')) >= new \DateTimeImmutable($checkIn->string('closes_at'))) {
            throw Problem::field('/check_in/closes_at', 'La fin doit suivre l\'ouverture.');
        }
    }

    private function checkGame(string $game): string
    {
        return $this->db->one('SELECT id FROM games WHERE id = :id', ['id' => $game])?->string('id')
            ?? throw Problem::field('/game_id', 'Jeu inconnu.');
    }

    private function withPreset(Fields $input): Fields
    {
        $id = $input->optionalString('preset_id');
        if (null === $id) {
            return $input;
        }
        $preset = $this->db->one('SELECT * FROM presets WHERE id = :id', ['id' => $id]);
        if (null === $preset || !\in_array($preset->optionalString('game_id'), [null, strtolower($input->string('game_id'))], true)) {
            throw Problem::field('/preset_id', 'Préréglage inconnu pour ce jeu.');
        }

        return new Fields($input->values + [
            'participation' => $preset->string('participation'),
            'ruleset' => $preset->json('ruleset')->values,
            'stages' => $preset->json('stages')->values,
        ]);
    }

    private function slug(string $name): string
    {
        $base = rtrim(substr(new AsciiSlugger('fr')->slug($name)->lower()->toString(), 0, 60), '-') ?: 'tournoi';
        $taken = null !== $this->db->one('SELECT 1 FROM tournaments WHERE slug = :slug', ['slug' => $base]);

        return $taken ? $base.'-'.bin2hex(random_bytes(4)) : $base;
    }

    /** @return array<string, scalar|null> colonnes des seuls champs reçus */
    private static function columns(Fields $input): array
    {
        $columns = [];
        foreach (['name', 'slug', 'description', 'game_id', 'participation', 'registration_mode', 'starts_at'] as $name) {
            if ($input->has($name)) {
                $columns[$name] = $input->optionalString($name);
            }
        }
        if ($input->has('capacity')) {
            $columns['capacity'] = $input->optionalInt('capacity');
        }
        if ($input->has('ruleset')) {
            $columns['ruleset'] = Json::object($input->array('ruleset'));
        }
        if ($input->has('check_in')) {
            $columns['check_in_opens_at'] = $input->child('check_in')->optionalString('opens_at');
            $columns['check_in_closes_at'] = $input->child('check_in')->optionalString('closes_at');
        }

        return $columns;
    }

    private function read(string $id): Fields
    {
        return $this->db->one(self::TOURNAMENT.' WHERE t.id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    /** @return list<Fields> */
    private function stages(string $tournament): array
    {
        return $this->db->all(View::STAGE.' WHERE s.tournament_id = :id ORDER BY s.position', ['id' => $tournament]);
    }

    /** @return array<string, mixed> */
    private static function summary(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'slug' => $row->string('slug'),
            'name' => $row->string('name'),
            'game' => ['id' => $row->string('game_id'), 'name' => $row->string('game_name'), 'abbreviation' => $row->string('game_abbreviation')],
            'participation' => $row->string('participation'),
            'state' => $row->string('state'),
            'capacity' => $row->optionalInt('capacity'),
            'entry_count' => $row->int('entry_count'),
            'starts_at' => $row->optionalTime('starts_at'),
            'version' => $row->int('version'),
        ];
    }

    /** @return array<string, mixed> */
    private function detail(string $id): array
    {
        $row = $this->read($id);
        $ruleset = $row->json('ruleset');

        return [
            ...self::summary($row),
            'description' => $row->string('description'),
            'ruleset' => $ruleset->values,
            'registration_mode' => $row->string('registration_mode'),
            'check_in' => null === $row->optionalString('check_in_opens_at') ? null : [
                'opens_at' => $row->time('check_in_opens_at'),
                'closes_at' => $row->time('check_in_closes_at'),
            ],
            'cancel_reason' => $row->optionalString('cancel_reason'),
            'stages' => array_map(static fn (Fields $stage): array => View::stage($stage, $ruleset), $this->stages($id)),
            'started_at' => $row->optionalTime('started_at'),
            'completed_at' => $row->optionalTime('completed_at'),
        ];
    }
}
