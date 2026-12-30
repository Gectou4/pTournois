<?php

declare(strict_types=1);

namespace App\Api;

use ApiPlatform\Metadata\ApiResource;
use ApiPlatform\Metadata\Delete;
use ApiPlatform\Metadata\Get;
use ApiPlatform\Metadata\GetCollection;
use ApiPlatform\Metadata\Patch;
use ApiPlatform\Metadata\Post;
use App\Auth\Identity;
use App\Db\Db;
use App\Fields;
use App\Http\Call;
use App\Http\Page;
use App\Http\Problem;
use App\Http\Reply;
use App\Team\Membership;
use Symfony\Component\HttpFoundation\Response;

#[ApiResource(operations: [
    new GetCollection('/teams', name: 'listTeams'),
    new Post('/teams', name: 'createTeam'),
    new Get('/teams/{team_id}', name: 'getTeam'),
    new Patch('/teams/{team_id}', name: 'updateTeam'),
    new Delete('/teams/{team_id}', name: 'archiveTeam'),
    new GetCollection('/teams/{team_id}/members', name: 'listTeamMembers'),
    new Post('/teams/{team_id}/members', name: 'addTeamMember'),
    new Patch('/teams/{team_id}/members/{member_id}', name: 'updateTeamMember'),
    new Delete('/teams/{team_id}/members/{member_id}', name: 'removeTeamMember'),
    new GetCollection('/teams/{team_id}/invitations', name: 'listTeamInvitations'),
    new Post('/teams/{team_id}/invitations', name: 'inviteTeamMember'),
    new GetCollection('/me/invitations', name: 'listMyInvitations'),
    new Delete('/invitations/{invitation_id}', name: 'deleteInvitation'),
    new Post('/invitations/{invitation_id}/accept', name: 'acceptInvitation'),
])]
final class Teams extends Endpoints
{
    private const string TEAM = 'SELECT t.*, lower(t.name) AS sort, p.handle AS owner_handle FROM teams t LEFT JOIN players p ON p.id = t.owner_player_id';

    private const string MEMBER = 'SELECT m.*, p.handle FROM team_members m JOIN players p ON p.id = m.player_id';

    private const string INVITATION = 'SELECT i.*, p.handle, t.name, t.tag, t.country, t.archived_at, t.owner_player_id, o.handle AS owner_handle
        FROM team_invitations i JOIN players p ON p.id = i.player_id JOIN teams t ON t.id = i.team_id LEFT JOIN players o ON o.id = t.owner_player_id';

    public function __construct(private readonly Db $db, private readonly Membership $membership)
    {
    }

    public function listTeams(Call $call): Response
    {
        $rows = $this->db->all(
            self::TEAM.' WHERE t.archived_at IS NULL
               AND (CAST(:q AS text) IS NULL OR t.name ILIKE :q)
               AND (CAST(:sort AS text) IS NULL OR (lower(t.name), t.id) > (:sort, CAST(:id AS uuid)))
             ORDER BY lower(t.name), t.id LIMIT :rows',
            ['q' => $call->search(), 'rows' => $call->limit() + 1, ...Page::after($call, ['sort', 'id'])],
        );

        return Reply::ok(Page::of($rows, $call->limit(), self::view(...), ['sort', 'id']));
    }

    public function createTeam(Call $call): Response
    {
        $player = $call->me()->player ?? throw Problem::forbidden();
        $input = $call->body();
        $id = Db::id();
        $this->db->atomic(function () use ($input, $id, $player): void {
            $this->db->insert('teams', [
                'id' => $id,
                'name' => $input->string('name'),
                'tag' => $input->string('tag'),
                'country' => $input->optionalString('country'),
                'owner_player_id' => $player,
            ]);
            $this->db->insert('team_members', ['id' => Db::id(), 'team_id' => $id, 'player_id' => $player, 'role' => 'captain']);
        });

        return Reply::created($this->read($id), '/teams/'.$id);
    }

    public function getTeam(Call $call): Response
    {
        return Reply::ok($this->read($call->id('team_id')));
    }

    public function updateTeam(Call $call): Response
    {
        $id = $call->id('team_id');
        $this->db->atomic(function () use ($call, $id): void {
            $this->lock($call, $id, $this->membership->owns(...));
            $input = $call->body();
            $columns = [];
            foreach (['name', 'tag', 'country', 'owner_player_id'] as $name) {
                if ($input->has($name)) {
                    $columns[$name] = $input->optionalString($name);
                }
            }
            if (isset($columns['owner_player_id']) && !$this->isActive($id, $columns['owner_player_id'])) {
                throw Problem::field('/owner_player_id', 'Le nouveau propriétaire doit être un membre actif.');
            }
            $this->db->update('teams', $columns, ['id' => $id]);
        });

        return Reply::ok($this->read($id));
    }

    public function archiveTeam(Call $call): Response
    {
        $id = $call->id('team_id');
        $this->db->atomic(function () use ($call, $id): void {
            $this->lock($call, $id, $this->membership->owns(...));
            $this->db->run('UPDATE teams SET archived_at = now(), updated_at = now() WHERE id = :id', ['id' => $id]);
            $this->db->run('DELETE FROM team_invitations WHERE team_id = :id', ['id' => $id]);
        });

        return Reply::none();
    }

    public function listTeamMembers(Call $call): Response
    {
        $id = $call->id('team_id');
        $this->read($id);

        return Reply::ok(['items' => array_map(self::member(...), $this->db->all(self::MEMBER.' WHERE m.team_id = :id ORDER BY m.joined_at, m.id', ['id' => $id]))]);
    }

    public function addTeamMember(Call $call): Response
    {
        $id = $call->id('team_id');
        $member = Db::id();
        $this->db->atomic(function () use ($call, $id, $member): void {
            $this->lock($call, $id, $this->membership->leads(...));
            [$columns, $hasAccount] = $this->proposal($call->body());
            if ($hasAccount && $columns['player_id'] !== $call->me()->player) {
                throw Problem::conflict('invitation-required', 'Ce joueur a un compte : il doit accepter une invitation.');
            }
            $this->db->insert('team_members', ['id' => $member, 'team_id' => $id, ...$columns]);
        });

        return Reply::ok(self::member($this->readMember($id, $member)), 201);
    }

    public function updateTeamMember(Call $call): Response
    {
        $id = $call->id('team_id');
        $member = $call->id('member_id');
        $this->db->atomic(function () use ($call, $id, $member): void {
            $team = $this->lock($call, $id, $this->membership->leads(...));
            $row = $this->readMember($id, $member);
            $input = $call->body();
            $columns = [];
            if ($input->has('role')) {
                $columns['role'] = $input->string('role');
            }
            if ($input->has('active')) {
                $columns['active'] = $input->bool('active');
            }
            if (false === ($columns['active'] ?? true) && $this->isLastOfOwner($team, $row)) {
                throw Problem::field('/active', 'Le propriétaire doit rester un membre actif.');
            }
            $this->db->update('team_members', $columns, ['id' => $member]);
        });

        return Reply::ok(self::member($this->readMember($id, $member)));
    }

    public function removeTeamMember(Call $call): Response
    {
        $id = $call->id('team_id');
        $member = $call->id('member_id');
        $this->db->atomic(function () use ($call, $id, $member): void {
            $team = $this->db->one('SELECT * FROM teams WHERE id = :id FOR UPDATE', ['id' => $id]) ?? throw Problem::notFound();
            $row = $this->readMember($id, $member);
            if ($call->me()->player !== $row->string('player_id')) {
                $this->lock($call, $id, $this->membership->leads(...));
            }
            if ($this->isLastOfOwner($team, $row)) {
                throw Problem::conflict('owner-cannot-leave');
            }
            $this->db->run('DELETE FROM team_members WHERE id = :id', ['id' => $member]);
        });

        return Reply::none();
    }

    public function listTeamInvitations(Call $call): Response
    {
        $id = $call->id('team_id');
        $this->read($id);
        if (!Membership::moderates($call->identity) && !$this->membership->leads($call->me(), $id)) {
            throw Problem::forbidden();
        }

        return $this->invitations('i.team_id', $id);
    }

    public function listMyInvitations(Call $call): Response
    {
        $player = $call->me()->player;

        return null === $player ? Reply::ok(['items' => []]) : $this->invitations('i.player_id', $player);
    }

    private function invitations(string $column, string $id): Response
    {
        return Reply::ok(['items' => array_map(self::invitation(...), $this->db->all(self::INVITATION." WHERE $column = :id ORDER BY i.created_at, i.id", ['id' => $id]))]);
    }

    public function inviteTeamMember(Call $call): Response
    {
        $id = $call->id('team_id');
        $invitation = Db::id();
        $this->db->atomic(function () use ($call, $id, $invitation): void {
            $this->lock($call, $id, $this->membership->leads(...));
            [$columns, $hasAccount] = $this->proposal($call->body());
            if (!$hasAccount) {
                throw Problem::field('/player_id', 'Ce joueur n\'a pas de compte : il s\'ajoute directement.');
            }
            if (null !== $this->db->one(
                'SELECT 1 FROM team_members WHERE team_id = :team AND player_id = :player AND game_id IS NOT DISTINCT FROM CAST(:game AS uuid)',
                ['team' => $id, 'player' => $columns['player_id'], 'game' => $columns['game_id']],
            )) {
                throw Problem::conflict('already-exists', 'Ce joueur est déjà membre.');
            }
            $this->db->insert('team_invitations', ['id' => $invitation, 'team_id' => $id, ...$columns]);
        });

        return Reply::ok(self::invitation($this->readInvitation($invitation)), 201);
    }

    public function deleteInvitation(Call $call): Response
    {
        $id = $call->id('invitation_id');
        $me = $call->me();
        $row = $this->readInvitation($id);
        if ($me->player !== $row->string('player_id') && !Membership::moderates($me) && !$this->membership->leads($me, $row->string('team_id'))) {
            throw Problem::notFound();
        }
        $this->db->run('DELETE FROM team_invitations WHERE id = :id', ['id' => $id]);

        return Reply::none();
    }

    public function acceptInvitation(Call $call): Response
    {
        $id = $call->id('invitation_id');
        $me = $call->me();
        $member = Db::id();
        $team = $this->db->atomic(function () use ($id, $me, $member): string {
            // L'équipe d'abord, comme toute écriture sur ses membres ; l'invitation a pu disparaître entre-temps.
            $team = $this->readInvitation($id)->string('team_id');
            $this->db->one('SELECT 1 FROM teams WHERE id = :id FOR UPDATE', ['id' => $team]);
            $row = $this->db->one(
                'DELETE FROM team_invitations WHERE id = :id AND player_id = CAST(:player AS uuid) RETURNING *',
                ['id' => $id, 'player' => $me->player],
            ) ?? throw Problem::notFound();
            $this->db->insert('team_members', [
                'id' => $member, 'team_id' => $team, 'player_id' => $row->string('player_id'),
                'game_id' => $row->optionalString('game_id'), 'role' => $row->string('role'),
            ]);

            return $team;
        });

        return Reply::ok(self::member($this->readMember($team, $member)));
    }

    /** @return array{array{player_id: string, game_id: ?string, role: string}, bool} colonnes, et si le joueur a un compte */
    private function proposal(Fields $input): array
    {
        $player = $input->string('player_id');
        $game = $input->optionalString('game_id');
        $row = $this->db->one('SELECT account_id FROM players WHERE id = :id', ['id' => $player])
            ?? throw Problem::field('/player_id', 'Joueur inconnu.');
        if (null !== $game && null === $this->db->one('SELECT 1 FROM games WHERE id = :id', ['id' => $game])) {
            throw Problem::field('/game_id', 'Jeu inconnu.');
        }

        return [
            ['player_id' => $player, 'game_id' => $game, 'role' => $input->optionalString('role') ?? 'member'],
            null !== $row->optionalString('account_id'),
        ];
    }

    private function readInvitation(string $id): Fields
    {
        return $this->db->one(self::INVITATION.' WHERE i.id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    /** @return array<string, mixed> */
    private static function invitation(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'team' => [...self::view($row), 'id' => $row->string('team_id')],
            'player' => ['id' => $row->string('player_id'), 'handle' => $row->string('handle')],
            'game_id' => $row->optionalString('game_id'),
            'role' => $row->string('role'),
            'created_at' => $row->time('created_at'),
        ];
    }

    /**
     * Verrouille une équipe active pour qui a le droit de la modifier.
     *
     * @param \Closure(?Identity, string): bool $allowed
     */
    private function lock(Call $call, string $id, \Closure $allowed): Fields
    {
        $row = $this->db->one('SELECT * FROM teams WHERE id = :id FOR UPDATE', ['id' => $id]) ?? throw Problem::notFound();
        $moderator = Membership::moderates($call->identity);
        if (!$moderator && !$allowed($call->me(), $id)) {
            throw Problem::forbidden();
        }
        if (null !== $row->optionalString('archived_at')) {
            throw Problem::conflict('invalid-transition', 'Cette équipe est dissoute.');
        }

        return $row;
    }

    private function isActive(string $team, string $player, ?string $except = null): bool
    {
        return null !== $this->db->one(
            'SELECT 1 FROM team_members WHERE team_id = :team AND player_id = :player AND active AND id IS DISTINCT FROM CAST(:except AS uuid) LIMIT 1',
            ['team' => $team, 'player' => $player, 'except' => $except],
        );
    }

    /** Un joueur peut être membre une fois par jeu : le propriétaire garde au moins une ligne active. */
    private function isLastOfOwner(Fields $team, Fields $member): bool
    {
        $player = $member->string('player_id');

        return $player === $team->optionalString('owner_player_id') && !$this->isActive($team->string('id'), $player, $member->string('id'));
    }

    private function readMember(string $team, string $member): Fields
    {
        return $this->db->one(self::MEMBER.' WHERE m.id = :id AND m.team_id = :team', ['id' => $member, 'team' => $team]) ?? throw Problem::notFound();
    }

    /** @return array<string, mixed> */
    private static function member(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'player' => ['id' => $row->string('player_id'), 'handle' => $row->string('handle')],
            'game_id' => $row->optionalString('game_id'),
            'role' => $row->string('role'),
            'active' => $row->bool('active'),
            'joined_at' => $row->time('joined_at'),
        ];
    }

    /** @return array<string, mixed> */
    private function read(string $id): array
    {
        return self::view($this->db->one(self::TEAM.' WHERE t.id = :id', ['id' => $id]) ?? throw Problem::notFound());
    }

    /** @return array<string, mixed> */
    private static function view(Fields $row): array
    {
        $owner = $row->optionalString('owner_player_id');

        return [
            'id' => $row->string('id'),
            'name' => $row->string('name'),
            'tag' => $row->string('tag'),
            'country' => $row->optionalString('country'),
            'owner' => null === $owner ? null : ['id' => $owner, 'handle' => $row->string('owner_handle')],
            'archived' => null !== $row->optionalString('archived_at'),
        ];
    }
}
