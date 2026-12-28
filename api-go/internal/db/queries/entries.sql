-- name: ListEntries :many
SELECT * FROM entries
WHERE tournament_id = @tournament_id
  AND (sqlc.narg('state')::text IS NULL OR state = sqlc.narg('state')::text)
  AND (sqlc.narg('after')::timestamptz IS NULL OR (created_at, id) > (sqlc.narg('after')::timestamptz, sqlc.narg('after_id')::uuid))
ORDER BY created_at, id LIMIT @rows::int;

-- name: GetEntry :one
SELECT * FROM entries WHERE id = $1;

-- name: EntryTournament :one
SELECT tournament_id FROM entries WHERE id = $1;

-- name: MembersOf :many
SELECT m.entry_id, m.role, p.id AS player_id, p.handle FROM entry_members m JOIN players p ON p.id = m.player_id
WHERE m.entry_id = ANY (@entries::uuid[]) ORDER BY m.role, lower(p.handle);

-- name: HasEntries :one
SELECT EXISTS (SELECT 1 FROM entries WHERE tournament_id = $1);

-- name: CountAccepted :one
SELECT count(*) FROM entries
WHERE tournament_id = $1 AND state IN ('accepted', 'checked_in', 'active', 'eliminated', 'finished');

-- name: PreviousEntry :one
SELECT e.id, e.state, EXISTS (SELECT 1 FROM stage_entries s WHERE s.entry_id = e.id) AS played FROM entries e
WHERE e.tournament_id = @tournament_id AND (e.player_id = sqlc.narg('player_id')::uuid OR e.team_id = sqlc.narg('team_id')::uuid);

-- name: CreateEntry :exec
INSERT INTO entries (id, tournament_id, kind, player_id, team_id, display_name, state) VALUES ($1, $2, $3, $4, $5, $6, $7);

-- name: RenewEntry :exec
-- Une réinscription prend la place d'une nouvelle dans l'ordre d'arrivée.
UPDATE entries SET display_name = $2, state = $3, state_reason = NULL, seed = NULL, checked_in_at = NULL,
       created_at = clock_timestamp(), updated_at = now()
WHERE id = $1;

-- name: SetEntryState :exec
UPDATE entries SET state = @state, state_reason = sqlc.narg('state_reason'),
       seed = CASE WHEN @drop_seed::boolean THEN NULL ELSE seed END,
       checked_in_at = CASE WHEN @state = 'checked_in' THEN now() ELSE checked_in_at END, updated_at = now()
WHERE id = @id;

-- name: TouchEntry :exec
UPDATE entries SET updated_at = now() WHERE id = $1;

-- name: DeleteRoster :exec
DELETE FROM entry_members WHERE entry_id = $1;

-- name: CreateRoster :copyfrom
INSERT INTO entry_members (entry_id, tournament_id, player_id, role) VALUES ($1, $2, $3, $4);

-- name: RetireRoster :exec
UPDATE entry_members SET active = false WHERE entry_id = $1;

-- name: AlreadyEntered :one
SELECT EXISTS (
    SELECT 1 FROM entry_members
    WHERE tournament_id = @tournament_id AND player_id = ANY (@players::uuid[]) AND active AND entry_id <> @entry_id);

-- name: EntriesToSeed :many
SELECT id FROM entries WHERE tournament_id = @tournament_id AND state = ANY (@states::text[]) ORDER BY seed NULLS LAST, created_at, id;

-- name: ListSeeds :many
SELECT seed::int AS seed, id, display_name FROM entries WHERE tournament_id = $1 AND seed IS NOT NULL ORDER BY entries.seed;

-- name: ClearSeeds :exec
UPDATE entries SET seed = NULL WHERE tournament_id = $1 AND seed IS NOT NULL;

-- name: WriteSeeds :exec
UPDATE entries e SET seed = array_position(@ids::uuid[], e.id), updated_at = now() WHERE e.tournament_id = @tournament_id AND e.id = ANY (@ids::uuid[]);

-- name: WithdrawAbsent :exec
WITH absent AS (
    UPDATE entries e SET state = 'withdrawn', state_reason = 'Absent au pointage', seed = NULL, updated_at = now()
    WHERE e.tournament_id = $1 AND e.state = 'accepted' RETURNING e.id)
UPDATE entry_members SET active = false WHERE entry_id IN (SELECT absent.id FROM absent);

-- name: IncompleteRosters :many
SELECT e.display_name FROM entries e
WHERE e.tournament_id = @tournament_id AND e.state IN ('accepted', 'checked_in')
  AND (SELECT count(*) FROM entry_members m WHERE m.entry_id = e.id AND m.role = 'starter') < @roster_size::int
ORDER BY e.created_at LIMIT 10;

-- name: ActivateEntries :exec
-- Les noms sont figés au démarrage.
UPDATE entries e SET state = 'active', updated_at = now(),
       display_name = COALESCE((SELECT handle FROM players WHERE players.id = e.player_id), (SELECT name FROM teams WHERE teams.id = e.team_id), e.display_name)
WHERE e.tournament_id = $1 AND e.state IN ('accepted', 'checked_in');

-- name: WithdrawnEntries :many
SELECT id FROM entries WHERE tournament_id = $1 AND state IN ('withdrawn', 'disqualified');

-- name: DisqualifiedEntries :many
SELECT id FROM entries WHERE tournament_id = $1 AND state = 'disqualified';

-- name: SetFinalRank :exec
UPDATE entries SET final_rank = @final_rank::int, updated_at = now() WHERE id = @id;

-- name: FinishEntries :exec
UPDATE entries SET state = 'finished', updated_at = now() WHERE tournament_id = $1 AND state = 'active';
