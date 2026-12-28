-- name: OpenRatings :exec
INSERT INTO ladder_ratings (stage_id, entry_id, initial_rating, rating)
SELECT s.stage_id, s.entry_id, @rating::int, @rating::int FROM stage_entries s WHERE s.stage_id = @stage_id ON CONFLICT DO NOTHING;

-- name: DeleteRatings :exec
DELETE FROM ladder_ratings WHERE stage_id = $1;

-- name: JoinStage :exec
INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed)
SELECT @stage_id::uuid, @entry_id::uuid, @tournament_id::uuid, COALESCE(max(s.seed), 0) + 1 FROM stage_entries s WHERE s.stage_id = @stage_id::uuid;

-- name: CreateRating :exec
INSERT INTO ladder_ratings (stage_id, entry_id, initial_rating, rating) VALUES (@stage_id, @entry_id, @rating::int, @rating::int);

-- name: ListRatings :many
SELECT s.entry_id, s.status, r.initial_rating, r.joined_at
FROM stage_entries s JOIN ladder_ratings r ON r.stage_id = s.stage_id AND r.entry_id = s.entry_id
WHERE s.stage_id = $1 ORDER BY s.seed;

-- name: UpdateRating :exec
UPDATE ladder_ratings SET rating = @rating, wins = @wins, draws = @draws, losses = @losses, last_played_at = sqlc.narg('last_played_at')
WHERE stage_id = @stage_id AND entry_id = @entry_id
  AND (rating, wins, draws, losses, last_played_at) IS DISTINCT FROM (@rating, @wins, @draws, @losses, sqlc.narg('last_played_at'));

-- name: LastMatchNumbers :one
SELECT COALESCE(max(position), 0)::int AS position, COALESCE(max(validation_no), 0)::bigint AS validation_no FROM matches WHERE stage_id = $1;

-- name: ExpiredChallenges :one
SELECT EXISTS (
    SELECT 1 FROM challenges c JOIN stages s ON s.id = c.stage_id
    WHERE s.tournament_id = $1 AND c.state = 'proposed' AND c.expires_at <= now());

-- name: ExpireChallenges :exec
UPDATE challenges c SET state = 'expired', updated_at = now() FROM stages s
WHERE s.id = c.stage_id AND s.tournament_id = $1 AND c.state = 'proposed' AND c.expires_at <= now();

-- name: CancelChallenges :exec
UPDATE challenges SET state = 'cancelled', updated_at = now()
WHERE stage_id = @stage_id AND state = 'proposed'
  AND (sqlc.narg('entry_id')::uuid IS NULL OR sqlc.narg('entry_id')::uuid IN (challenger_entry_id, challenged_entry_id));

-- name: DeleteChallenges :exec
DELETE FROM challenges WHERE stage_id = $1;

-- name: ChallengeScope :one
SELECT c.stage_id, s.tournament_id FROM challenges c JOIN stages s ON s.id = c.stage_id WHERE c.id = $1;

-- name: ListChallenges :many
SELECT sqlc.embed(c), a.display_name AS challenger_name, b.display_name AS challenged_name
FROM challenges c JOIN entries a ON a.id = c.challenger_entry_id JOIN entries b ON b.id = c.challenged_entry_id
WHERE c.stage_id = @stage_id
  AND (sqlc.narg('id')::uuid IS NULL OR c.id = sqlc.narg('id')::uuid)
  AND (sqlc.narg('state')::text IS NULL OR c.state = sqlc.narg('state')::text)
  AND (sqlc.narg('entry_id')::uuid IS NULL OR sqlc.narg('entry_id')::uuid IN (c.challenger_entry_id, c.challenged_entry_id))
  AND (sqlc.narg('after')::timestamptz IS NULL OR (c.created_at, c.id) < (sqlc.narg('after')::timestamptz, sqlc.narg('after_id')::uuid))
ORDER BY c.created_at DESC, c.id DESC LIMIT @rows::int;

-- name: CreateChallenge :exec
INSERT INTO challenges (id, stage_id, challenger_entry_id, challenged_entry_id, awaiting_entry_id, proposed_for, message, expires_at)
VALUES (@id, @stage_id, @challenger_entry_id, @challenged_entry_id, @challenged_entry_id, @proposed_for, @message, @expires_at);

-- name: UpdateChallenge :exec
UPDATE challenges SET state = $2, awaiting_entry_id = $3, proposed_for = $4, message = $5, expires_at = $6, match_id = $7, updated_at = now()
WHERE id = $1;

-- name: OpenBetween :one
SELECT (EXISTS (
    SELECT 1 FROM challenges c WHERE c.stage_id = @stage_id AND c.state = 'proposed'
      AND ((c.challenger_entry_id = @a AND c.challenged_entry_id = @b) OR (c.challenger_entry_id = @b AND c.challenged_entry_id = @a)))
  OR EXISTS (
    SELECT 1 FROM matches m JOIN match_slots x ON x.match_id = m.id JOIN match_slots y ON y.match_id = m.id
    WHERE m.stage_id = @stage_id AND m.state NOT IN ('completed', 'cancelled') AND x.entry_id = @a AND y.entry_id = @b))::boolean;

-- name: CountOpenChallenges :one
SELECT count(*) FROM challenges
WHERE stage_id = @stage_id AND state = 'proposed' AND @entry_id::uuid IN (challenger_entry_id, challenged_entry_id);

-- name: RatingGap :one
SELECT abs(a.rating - b.rating)::int FROM ladder_ratings a, ladder_ratings b
WHERE a.stage_id = @stage_id AND b.stage_id = @stage_id AND a.entry_id = @a AND b.entry_id = @b;

-- name: PlayedSince :one
SELECT EXISTS (
    SELECT 1 FROM matches m JOIN match_slots x ON x.match_id = m.id JOIN match_slots y ON y.match_id = m.id
    WHERE m.stage_id = @stage_id AND m.state = 'completed' AND m.completed_at > now() - @hours::int * interval '1 hour'
      AND x.entry_id = @a AND y.entry_id = @b);

-- name: ActiveEntriesOfPlayer :many
-- Participants actifs de l'étape que ce joueur pourrait représenter ; les droits se vérifient ensuite.
SELECT e.* FROM entries e JOIN stage_entries s ON s.entry_id = e.id AND s.stage_id = @stage_id AND s.status = 'active'
WHERE e.player_id = @player_id::uuid
   OR EXISTS (SELECT 1 FROM entry_members m WHERE m.entry_id = e.id AND m.player_id = @player_id::uuid)
   OR EXISTS (SELECT 1 FROM teams t WHERE t.id = e.team_id AND t.owner_player_id = @player_id::uuid)
   OR EXISTS (SELECT 1 FROM team_members t WHERE t.team_id = e.team_id AND t.player_id = @player_id::uuid)
ORDER BY e.created_at, e.id;
