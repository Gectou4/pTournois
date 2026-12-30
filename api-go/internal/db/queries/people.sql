-- name: ListPlayers :many
SELECT sqlc.embed(players), lower(handle)::text AS sort FROM players
WHERE (sqlc.narg('q')::text IS NULL OR handle ILIKE sqlc.narg('q')::text)
  AND (sqlc.narg('after')::text IS NULL OR (lower(handle), id) > (sqlc.narg('after')::text, sqlc.narg('after_id')::uuid))
ORDER BY lower(handle), id LIMIT @rows::int;

-- name: GetPlayer :one
SELECT * FROM players WHERE id = $1;

-- name: LockPlayer :one
SELECT * FROM players WHERE id = $1 FOR UPDATE;

-- name: PlayerOfAccount :one
SELECT * FROM players WHERE account_id = @account_id::uuid;

-- name: KnownPlayers :many
SELECT id FROM players WHERE id = ANY (@ids::uuid[]);

-- name: CreatePlayer :one
INSERT INTO players (id, account_id, handle, country, game_accounts) VALUES ($1, $2, $3, $4, $5) RETURNING *;

-- name: UpdatePlayer :one
UPDATE players SET handle = $2, country = $3, game_accounts = $4, updated_at = now() WHERE id = $1 RETURNING *;

-- name: ListTeams :many
SELECT sqlc.embed(t), p.handle AS owner_handle, lower(t.name)::text AS sort
FROM teams t LEFT JOIN players p ON p.id = t.owner_player_id
WHERE t.archived_at IS NULL
  AND (sqlc.narg('q')::text IS NULL OR t.name ILIKE sqlc.narg('q')::text)
  AND (sqlc.narg('after')::text IS NULL OR (lower(t.name), t.id) > (sqlc.narg('after')::text, sqlc.narg('after_id')::uuid))
ORDER BY lower(t.name), t.id LIMIT @rows::int;

-- name: GetTeam :one
SELECT sqlc.embed(t), p.handle AS owner_handle FROM teams t LEFT JOIN players p ON p.id = t.owner_player_id WHERE t.id = $1;

-- name: LockTeam :one
SELECT * FROM teams WHERE id = $1 FOR UPDATE;

-- name: CreateTeam :exec
INSERT INTO teams (id, name, tag, country, owner_player_id) VALUES ($1, $2, $3, $4, $5);

-- name: UpdateTeam :exec
UPDATE teams SET name = $2, tag = $3, country = $4, owner_player_id = $5, updated_at = now() WHERE id = $1;

-- name: ArchiveTeam :exec
UPDATE teams SET archived_at = now(), updated_at = now() WHERE id = $1;

-- name: OwnsTeam :one
SELECT EXISTS (SELECT 1 FROM teams WHERE id = @team_id AND owner_player_id = @player_id::uuid AND archived_at IS NULL);

-- name: LeadsTeam :one
SELECT EXISTS (
    SELECT 1 FROM teams t WHERE t.id = @team_id AND t.archived_at IS NULL
      AND (t.owner_player_id = @player_id::uuid OR EXISTS (
          SELECT 1 FROM team_members m WHERE m.team_id = t.id AND m.player_id = @player_id::uuid AND m.role = 'captain' AND m.active)));

-- name: ListTeamMembers :many
SELECT sqlc.embed(m), p.handle FROM team_members m JOIN players p ON p.id = m.player_id WHERE m.team_id = $1 ORDER BY m.joined_at, m.id;

-- name: GetTeamMember :one
SELECT sqlc.embed(m), p.handle FROM team_members m JOIN players p ON p.id = m.player_id WHERE m.id = @id AND m.team_id = @team_id;

-- name: CreateTeamMember :exec
INSERT INTO team_members (id, team_id, player_id, game_id, role) VALUES ($1, $2, $3, $4, $5);

-- name: UpdateTeamMember :exec
UPDATE team_members SET role = $2, active = $3 WHERE id = $1;

-- name: DeleteTeamMember :exec
DELETE FROM team_members WHERE id = $1;

-- name: IsActiveMember :one
SELECT EXISTS (
    SELECT 1 FROM team_members
    WHERE team_id = @team_id AND player_id = @player_id AND active AND id IS DISTINCT FROM sqlc.narg('except')::uuid);

-- name: TeamPlayers :many
-- Un rôle propre au jeu l'emporte sur le rôle général : il vient après.
SELECT player_id, role FROM team_members
WHERE team_id = @team_id AND active AND (game_id IS NULL OR game_id = @game_id::uuid)
ORDER BY game_id NULLS FIRST, joined_at;

-- name: IsMember :one
SELECT EXISTS (
    SELECT 1 FROM team_members WHERE team_id = @team_id AND player_id = @player_id AND game_id IS NOT DISTINCT FROM sqlc.narg('game_id')::uuid);

-- name: ListInvitations :many
-- D'une équipe ou d'un joueur.
SELECT sqlc.embed(i), sqlc.embed(t), p.handle, o.handle AS owner_handle
FROM team_invitations i JOIN players p ON p.id = i.player_id JOIN teams t ON t.id = i.team_id LEFT JOIN players o ON o.id = t.owner_player_id
WHERE i.team_id = sqlc.narg('team_id')::uuid OR i.player_id = sqlc.narg('player_id')::uuid ORDER BY i.created_at, i.id;

-- name: GetInvitation :one
SELECT sqlc.embed(i), sqlc.embed(t), p.handle, o.handle AS owner_handle
FROM team_invitations i JOIN players p ON p.id = i.player_id JOIN teams t ON t.id = i.team_id LEFT JOIN players o ON o.id = t.owner_player_id
WHERE i.id = $1;

-- name: CreateInvitation :exec
INSERT INTO team_invitations (id, team_id, player_id, game_id, role) VALUES ($1, $2, $3, $4, $5);

-- name: DeleteInvitation :exec
DELETE FROM team_invitations WHERE id = $1;

-- name: TakeInvitation :one
DELETE FROM team_invitations WHERE id = $1 AND player_id = $2 RETURNING *;

-- name: DeleteTeamInvitations :exec
DELETE FROM team_invitations WHERE team_id = $1;
