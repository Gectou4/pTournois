-- name: ListStages :many
SELECT sqlc.embed(s), (SELECT count(*) FROM stage_entries e WHERE e.stage_id = s.id) AS entry_count
FROM stages s WHERE s.tournament_id = $1 ORDER BY s.position;

-- name: GetStage :one
SELECT sqlc.embed(s), (SELECT count(*) FROM stage_entries e WHERE e.stage_id = s.id) AS entry_count FROM stages s WHERE s.id = $1;

-- name: StageAt :one
SELECT * FROM stages WHERE tournament_id = $1 AND position = $2;

-- name: OpenLadder :one
SELECT * FROM stages WHERE tournament_id = $1 AND type = 'ladder' AND state IN ('ready', 'running');

-- name: OpenStagesOf :many
SELECT s.* FROM stages s JOIN stage_entries e ON e.stage_id = s.id WHERE e.entry_id = $1 AND s.state <> 'completed' ORDER BY s.position;

-- name: ExcludedFromOpenStage :one
-- Vrai si une étape en cours a été générée sans ce participant, qui devait la jouer : c'est la première, ou il était
-- qualifié par la précédente.
SELECT EXISTS (
SELECT 1 FROM stages s JOIN entries e ON e.tournament_id = s.tournament_id
WHERE e.id = @entry_id AND s.state IN ('ready', 'running')
  AND (s.position = 1 OR EXISTS (
      SELECT 1 FROM stage_entries q JOIN stages p ON p.id = q.stage_id
      WHERE p.tournament_id = s.tournament_id AND p.position = s.position - 1 AND q.entry_id = e.id AND q.status = 'advanced')));

-- name: RecallExcluded :exec
-- Remet dans la liste, comme retirés, les disqualifiés d'avant la génération : ils peuvent de nouveau être réintégrés.
INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed, status)
SELECT s.id, e.id, e.tournament_id,
       (SELECT COALESCE(max(m.seed), 0) FROM stage_entries m WHERE m.stage_id = s.id) + row_number() OVER (ORDER BY e.seed NULLS LAST, e.created_at, e.id),
       'withdrawn'
FROM stages s JOIN entries e ON e.tournament_id = s.tournament_id AND e.state = 'disqualified'
WHERE s.id = @stage_id AND NOT EXISTS (SELECT 1 FROM stage_entries x WHERE x.stage_id = s.id AND x.entry_id = e.id)
  AND (s.position = 1 OR EXISTS (
      SELECT 1 FROM stage_entries q JOIN stages p ON p.id = q.stage_id
      WHERE p.tournament_id = s.tournament_id AND p.position = s.position - 1 AND q.entry_id = e.id AND q.status = 'advanced'));

-- name: CreateStage :exec
INSERT INTO stages (id, tournament_id, position, name, type, config, qualification) VALUES ($1, $2, $3, $4, $5, $6, $7);

-- name: UpdateStage :exec
UPDATE stages SET name = $2, type = $3, config = $4, qualification = $5, version = version + 1, updated_at = now() WHERE id = $1;

-- name: DeleteStage :exec
DELETE FROM stages WHERE id = $1;

-- name: ShiftStages :exec
UPDATE stages SET position = position - 1, version = version + 1, updated_at = now() WHERE tournament_id = $1 AND position > $2;

-- name: SetStageState :exec
UPDATE stages SET state = $2, version = version + 1, updated_at = now() WHERE id = $1;

-- name: TouchStage :exec
UPDATE stages SET version = version + 1, updated_at = now() WHERE id = $1;

-- name: MarkRunning :exec
UPDATE stages SET state = 'running', version = version + 1, updated_at = now() WHERE id = $1 AND state = 'ready';

-- name: ListStageEntries :many
SELECT s.entry_id, s.seed, s.status, e.display_name, g.number AS pool
FROM stage_entries s JOIN entries e ON e.id = s.entry_id LEFT JOIN stage_groups g ON g.id = s.group_id
WHERE s.stage_id = $1 ORDER BY s.seed;

-- name: DeleteStageEntries :exec
DELETE FROM stage_entries WHERE stage_id = $1;

-- name: CreateStageEntries :copyfrom
INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed, status) VALUES ($1, $2, $3, $4, $5);

-- name: SetStageEntryStatus :exec
UPDATE stage_entries SET status = $3 WHERE stage_id = $1 AND entry_id = $2;

-- name: SetPool :exec
UPDATE stage_entries SET group_id = @group_id::uuid WHERE stage_id = @stage_id AND entry_id = ANY (@entries::uuid[]);

-- name: ResetStageEntries :exec
UPDATE stage_entries SET group_id = NULL, status = CASE status WHEN 'withdrawn' THEN status ELSE 'active' END WHERE stage_id = $1;

-- name: ReactivateStageEntries :exec
UPDATE stage_entries SET status = 'active' WHERE stage_id = $1 AND status <> 'withdrawn';

-- name: WithdrawGoneEntries :exec
-- Retiré depuis la clôture : ses rencontres jouées restent acquises, mais il ne se qualifie plus.
UPDATE stage_entries s SET status = 'withdrawn' FROM entries e
WHERE s.stage_id = $1 AND e.id = s.entry_id AND e.state IN ('withdrawn', 'disqualified');

-- name: SplitQualified :exec
UPDATE stage_entries s SET status = CASE WHEN EXISTS (
    SELECT 1 FROM stage_entries n WHERE n.stage_id = @next_id AND n.entry_id = s.entry_id) THEN 'advanced' ELSE 'eliminated' END
WHERE s.stage_id = @stage_id AND s.status <> 'withdrawn';

-- name: EliminateEntries :exec
UPDATE entries e SET state = 'eliminated', updated_at = now() FROM stage_entries s
WHERE s.stage_id = $1 AND s.entry_id = e.id AND s.status = 'eliminated' AND e.state = 'active';

-- name: ReviveEntries :exec
UPDATE entries e SET state = 'active', updated_at = now() FROM stage_entries s
WHERE s.stage_id = $1 AND s.entry_id = e.id AND s.status = 'eliminated' AND e.state = 'eliminated';

-- name: ListGroups :many
SELECT * FROM stage_groups WHERE stage_id = $1;

-- name: CreateGroup :exec
INSERT INTO stage_groups (id, stage_id, kind, number) VALUES ($1, $2, $3, $4);

-- name: DeleteGroups :exec
DELETE FROM stage_groups WHERE stage_id = $1;

-- name: ListStandings :many
SELECT t.entry_id, t.rank, t.placement_from, t.placement_to, t.stats, g.number
FROM stage_standings t JOIN stage_groups g ON g.id = t.group_id WHERE t.stage_id = $1 ORDER BY g.number, t.rank;

-- name: CreateStandings :copyfrom
INSERT INTO stage_standings (stage_id, group_id, entry_id, rank, placement_from, placement_to, stats) VALUES ($1, $2, $3, $4, $5, $6, $7);

-- name: DeleteStandings :exec
DELETE FROM stage_standings WHERE stage_id = $1;
