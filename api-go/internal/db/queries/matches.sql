-- name: MatchScope :one
SELECT m.stage_id, s.tournament_id FROM matches m JOIN stages s ON s.id = m.stage_id WHERE m.id = $1;

-- name: ListMatches :many
-- La clé de tri suit l'ordre de lecture d'une étape ; elle sert aussi de curseur.
WITH sorted AS (
    SELECT m.id, g.kind AS group_kind, g.number AS group_number, s.state AS stage_state,
           concat_ws('-', array_position(ARRAY['pool', 'winners', 'losers', 'final', 'third_place', 'swiss', 'ffa', 'ladder'], g.kind),
                     lpad(g.number::text, 6, '0'), lpad(m.round::text, 6, '0'), lpad(m.position::text, 10, '0'))::text AS sort
    FROM matches m JOIN stage_groups g ON g.id = m.group_id JOIN stages s ON s.id = m.stage_id
    WHERE m.stage_id = @stage_id
      AND (sqlc.narg('id')::uuid IS NULL OR m.id = sqlc.narg('id')::uuid)
      AND (sqlc.narg('state')::text IS NULL OR m.state = sqlc.narg('state')::text)
      AND (sqlc.narg('round')::int IS NULL OR m.round = sqlc.narg('round')::int)
      AND (sqlc.narg('entry_id')::uuid IS NULL OR EXISTS (
              SELECT 1 FROM match_slots x WHERE x.match_id = m.id AND x.entry_id = sqlc.narg('entry_id')::uuid)))
SELECT sqlc.embed(m), o.group_kind, o.group_number, o.stage_state, o.sort
FROM matches m JOIN sorted o ON o.id = m.id
WHERE sqlc.narg('after')::text IS NULL OR o.sort COLLATE "C" > sqlc.narg('after')::text
ORDER BY o.sort COLLATE "C" LIMIT sqlc.narg('rows')::int;

-- name: SlotsOf :many
SELECT sqlc.embed(p), f.key AS source_key, e.display_name
FROM match_slots p LEFT JOIN matches f ON f.id = p.source_match_id LEFT JOIN entries e ON e.id = p.entry_id
WHERE p.match_id = ANY (@matches::uuid[]) ORDER BY p.match_id, p.number;

-- name: GamesOf :many
SELECT * FROM match_games WHERE match_id = ANY (@matches::uuid[]) ORDER BY match_id, number;

-- name: GameResultsOf :many
SELECT * FROM game_results WHERE match_id = ANY (@matches::uuid[]) ORDER BY match_id, game_number, slot;

-- name: VetoesOf :many
SELECT * FROM match_vetoes WHERE match_id = ANY (@matches::uuid[]) ORDER BY match_id, step;

-- name: CreateMatches :copyfrom
INSERT INTO matches (id, stage_id, group_id, key, round, position, best_of, state, outcome, completed_at, scheduled_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11);

-- name: CreateSlots :copyfrom
INSERT INTO match_slots (match_id, stage_id, number, source_type, source_seed, source_match_id, entry_id, score, result, rank, forfeited, auto_forfeit)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12);

-- name: UpdateMatch :exec
UPDATE matches SET state = @state, outcome = @outcome, completed_at = @completed_at, started_at = @started_at, validation_no = @validation_no,
       version = version + 1, updated_at = now()
WHERE id = @id;

-- name: SetMatchState :exec
UPDATE matches SET state = $2, version = version + 1, updated_at = now() WHERE id = $1;

-- name: TouchMatch :exec
UPDATE matches SET version = version + 1, updated_at = now() WHERE id = $1;

-- name: StartMatch :exec
UPDATE matches SET state = 'live', started_at = now(), version = version + 1, updated_at = now() WHERE id = $1;

-- name: ScheduleMatch :exec
UPDATE matches SET scheduled_at = $2, version = version + 1, updated_at = now() WHERE id = $1;

-- name: FreeSlots :exec
-- Libère les places avant de les remplir : deux participants peuvent s'échanger.
UPDATE match_slots SET entry_id = NULL WHERE match_id = $1 AND source_type IN ('seed', 'winner', 'loser');

-- name: UpdateSlot :exec
UPDATE match_slots SET entry_id = $3, score = $4, result = $5, rank = $6, forfeited = $7, auto_forfeit = $8 WHERE match_id = $1 AND number = $2;

-- name: ClearSlots :exec
UPDATE match_slots SET score = NULL, result = NULL, rank = NULL, forfeited = false, auto_forfeit = false WHERE match_id = $1;

-- name: DeleteGames :exec
DELETE FROM match_games WHERE match_id = $1;

-- name: CreateGames :copyfrom
INSERT INTO match_games (match_id, number, map_id) VALUES ($1, $2, $3);

-- name: CreateGameResults :copyfrom
INSERT INTO game_results (match_id, game_number, slot, value, option_id) VALUES ($1, $2, $3, $4, $5);

-- name: DeleteVetoes :exec
DELETE FROM match_vetoes WHERE match_id = $1;

-- name: CreateVeto :exec
INSERT INTO match_vetoes (match_id, step, slot, action, map_id) VALUES ($1, $2, $3, $4, $5);

-- name: DeleteRound :exec
DELETE FROM matches WHERE stage_id = $1 AND round = $2;

-- name: ListReports :many
SELECT * FROM score_reports WHERE match_id = $1 ORDER BY slot;

-- name: DeleteReport :exec
DELETE FROM score_reports WHERE match_id = $1 AND slot = $2;

-- name: DeleteReports :exec
DELETE FROM score_reports WHERE match_id = $1;

-- name: CreateReport :exec
INSERT INTO score_reports (id, match_id, slot, account_id, games, evidence_url, note) VALUES ($1, $2, $3, $4, $5, $6, $7);

-- name: CreateCorrection :exec
INSERT INTO match_corrections (id, match_id, account_id, previous, current, reason) VALUES ($1, $2, $3, $4, $5, $6);

-- name: CorrectedMatches :many
SELECT DISTINCT c.match_id FROM match_corrections c JOIN matches m ON m.id = c.match_id WHERE m.stage_id = $1;

-- name: AbandonMatches :exec
UPDATE matches m SET state = 'cancelled', version = m.version + 1, updated_at = now() FROM stages s
WHERE s.id = m.stage_id AND s.tournament_id = $1 AND m.state NOT IN ('completed', 'cancelled');

-- name: ExpiredReports :many
SELECT m.id, m.stage_id, r.games, (r.created_at + (t.ruleset->>'auto_confirm_after')::int * interval '1 minute')::timestamptz AS deadline
FROM tournaments t JOIN stages s ON s.tournament_id = t.id JOIN matches m ON m.stage_id = s.id JOIN score_reports r ON r.match_id = m.id
WHERE t.id = $1 AND t.state = 'in_progress' AND s.state = 'running' AND m.state = 'reported'
  AND COALESCE(t.ruleset->>'confirmation', 'opponent') = 'opponent'
  AND r.created_at + (t.ruleset->>'auto_confirm_after')::int * interval '1 minute' <= now()
ORDER BY r.created_at, m.id;
