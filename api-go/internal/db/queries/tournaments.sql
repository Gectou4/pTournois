-- name: ListTournaments :many
SELECT sqlc.embed(t), g.name AS game_name, g.abbreviation AS game_abbreviation,
       (SELECT count(*) FROM entries e WHERE e.tournament_id = t.id
        AND e.state IN ('accepted', 'checked_in', 'active', 'eliminated', 'finished')) AS entry_count
FROM tournaments t JOIN games g ON g.id = t.game_id
WHERE (t.state <> 'draft' OR @see_drafts::boolean OR EXISTS (
          SELECT 1 FROM tournament_staff s WHERE s.tournament_id = t.id AND s.account_id = sqlc.narg('me')::uuid))
  AND (sqlc.narg('q')::text IS NULL OR t.name ILIKE sqlc.narg('q')::text)
  AND (sqlc.narg('state')::text IS NULL OR t.state = sqlc.narg('state')::text)
  AND (sqlc.narg('game_id')::uuid IS NULL OR t.game_id = sqlc.narg('game_id')::uuid)
  AND (sqlc.narg('after')::timestamptz IS NULL OR (t.created_at, t.id) < (sqlc.narg('after')::timestamptz, sqlc.narg('after_id')::uuid))
ORDER BY t.created_at DESC, t.id DESC LIMIT @rows::int;

-- name: GetTournament :one
SELECT sqlc.embed(t), g.name AS game_name, g.abbreviation AS game_abbreviation,
       (SELECT count(*) FROM entries e WHERE e.tournament_id = t.id
        AND e.state IN ('accepted', 'checked_in', 'active', 'eliminated', 'finished')) AS entry_count
FROM tournaments t JOIN games g ON g.id = t.game_id WHERE t.id = $1;

-- name: ReadTournament :one
SELECT sqlc.embed(t), s.role AS my_role FROM tournaments t
LEFT JOIN tournament_staff s ON s.tournament_id = t.id AND s.account_id = sqlc.narg('me')::uuid
WHERE t.id = @id;

-- name: LockTournament :one
SELECT sqlc.embed(t), s.role AS my_role FROM tournaments t
LEFT JOIN tournament_staff s ON s.tournament_id = t.id AND s.account_id = sqlc.narg('me')::uuid
WHERE t.id = @id FOR UPDATE OF t;

-- name: SlugTaken :one
SELECT EXISTS (SELECT 1 FROM tournaments WHERE slug = $1);

-- name: CreateTournament :exec
INSERT INTO tournaments (id, slug, name, description, game_id, participation, ruleset, capacity, registration_mode,
                         check_in_opens_at, check_in_closes_at, starts_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12);

-- name: UpdateTournament :exec
UPDATE tournaments SET slug = $2, name = $3, description = $4, game_id = $5, participation = $6, ruleset = $7, capacity = $8,
       registration_mode = $9, check_in_opens_at = $10, check_in_closes_at = $11, starts_at = $12,
       version = version + 1, updated_at = now()
WHERE id = $1;

-- name: SetTournamentState :exec
UPDATE tournaments SET state = @state, cancel_reason = sqlc.narg('cancel_reason'),
       started_at = CASE WHEN @state = 'in_progress' THEN now() ELSE started_at END,
       completed_at = CASE WHEN @state = 'completed' THEN now() ELSE completed_at END,
       version = version + 1, updated_at = now()
WHERE id = @id;

-- name: DeleteTournament :exec
DELETE FROM tournaments WHERE id = $1;

-- name: ListStaff :many
SELECT s.account_id, s.role, p.id AS player_id, p.handle FROM tournament_staff s LEFT JOIN players p ON p.account_id = s.account_id
WHERE s.tournament_id = @tournament_id AND (sqlc.narg('account_id')::uuid IS NULL OR s.account_id = sqlc.narg('account_id')::uuid)
ORDER BY array_position(ARRAY['owner', 'organizer', 'referee'], s.role), s.account_id;

-- name: DemoteOwner :exec
UPDATE tournament_staff SET role = 'organizer' WHERE tournament_id = $1 AND role = 'owner';

-- name: SetStaff :exec
INSERT INTO tournament_staff (tournament_id, account_id, role) VALUES ($1, $2, $3)
ON CONFLICT (tournament_id, account_id) DO UPDATE SET role = excluded.role;

-- name: DeleteStaff :exec
DELETE FROM tournament_staff WHERE tournament_id = $1 AND account_id = $2;
