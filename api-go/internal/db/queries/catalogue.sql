-- name: ListGames :many
SELECT sqlc.embed(games), lower(name)::text AS sort FROM games
WHERE (sqlc.narg('q')::text IS NULL OR name ILIKE sqlc.narg('q')::text)
  AND (sqlc.narg('after')::text IS NULL OR (lower(name), id) > (sqlc.narg('after')::text, sqlc.narg('after_id')::uuid))
ORDER BY lower(name), id LIMIT @rows::int;

-- name: GetGame :one
SELECT * FROM games WHERE id = $1;

-- name: LockGame :one
SELECT * FROM games WHERE id = $1 FOR UPDATE;

-- name: CreateGame :exec
INSERT INTO games (id, name, abbreviation) VALUES ($1, $2, $3);

-- name: UpdateGame :exec
UPDATE games SET name = $2, abbreviation = $3, updated_at = now() WHERE id = $1;

-- name: ListMaps :many
SELECT * FROM game_maps WHERE game_id = $1 ORDER BY lower(name);

-- name: CreateMap :exec
INSERT INTO game_maps (id, game_id, name) VALUES ($1, $2, $3);

-- name: RestoreMap :exec
UPDATE game_maps SET name = $2, archived = false WHERE id = $1;

-- name: DropMap :execrows
-- Rien n'est supprimé si une rencontre, un tournoi ou un préréglage s'en sert.
DELETE FROM game_maps i WHERE i.id = $1
  AND NOT EXISTS (SELECT 1 FROM match_games WHERE map_id = i.id)
  AND NOT EXISTS (SELECT 1 FROM match_vetoes WHERE map_id = i.id)
  AND NOT EXISTS (SELECT 1 FROM score_reports WHERE games @> jsonb_build_array(jsonb_build_object('map_id', i.id)))
  AND NOT EXISTS (SELECT 1 FROM tournaments WHERE ruleset->'map_pool' @> to_jsonb(i.id))
  AND NOT EXISTS (SELECT 1 FROM presets WHERE ruleset->'map_pool' @> to_jsonb(i.id));

-- name: ArchiveMap :exec
UPDATE game_maps SET archived = true WHERE id = $1;

-- name: ShareGame :exec
-- Empêche replaceGame de supprimer une carte ou un choix entre son contrôle et son enregistrement.
SELECT 1 FROM games WHERE id = $1 FOR SHARE;

-- name: KnownMaps :many
SELECT id FROM game_maps WHERE game_id = $1 AND id = ANY (@ids::uuid[]);

-- name: ListOptions :many
SELECT * FROM game_options WHERE game_id = $1 ORDER BY kind, lower(name);

-- name: CreateOption :exec
INSERT INTO game_options (id, game_id, kind, name) VALUES ($1, $2, $3, $4);

-- name: RestoreOption :exec
UPDATE game_options SET name = $2, archived = false WHERE id = $1;

-- name: DropOption :execrows
DELETE FROM game_options i WHERE i.id = $1
  AND NOT EXISTS (SELECT 1 FROM game_results WHERE option_id = i.id)
  AND NOT EXISTS (SELECT 1 FROM score_reports WHERE games @> jsonb_build_array(jsonb_build_object('option_ids', jsonb_build_array(i.id))));

-- name: ArchiveOption :exec
UPDATE game_options SET archived = true WHERE id = $1;

-- name: KnownOptions :many
SELECT id FROM game_options WHERE game_id = $1 AND kind = $2 AND id = ANY (@ids::uuid[]);

-- name: ListPresets :many
SELECT * FROM presets
WHERE sqlc.narg('game_id')::uuid IS NULL OR game_id IS NULL OR game_id = sqlc.narg('game_id')::uuid
ORDER BY lower(name), id;

-- name: GetPreset :one
SELECT * FROM presets WHERE id = $1;

-- name: CreatePreset :one
INSERT INTO presets (id, game_id, name, participation, ruleset, stages) VALUES ($1, $2, $3, $4, $5, $6) RETURNING *;

-- name: UpdatePreset :one
UPDATE presets SET game_id = $2, name = $3, participation = $4, ruleset = $5, stages = $6, updated_at = now() WHERE id = $1 RETURNING *;

-- name: DeletePreset :execrows
DELETE FROM presets WHERE id = $1;
