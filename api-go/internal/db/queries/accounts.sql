-- name: GetAccount :one
SELECT * FROM accounts WHERE id = $1;

-- name: LockAccount :one
SELECT * FROM accounts WHERE id = $1 FOR UPDATE;

-- name: IsActiveAccount :one
SELECT EXISTS (SELECT 1 FROM accounts WHERE id = $1 AND status = 'active');

-- name: ActiveAccountByEmail :one
SELECT id FROM accounts WHERE lower(email) = lower(@email::text) AND status = 'active';

-- name: ListAccounts :many
SELECT a.* FROM accounts a LEFT JOIN players p ON p.account_id = a.id
WHERE (sqlc.narg('q')::text IS NULL OR a.email ILIKE sqlc.narg('q')::text OR p.handle ILIKE sqlc.narg('q')::text)
  AND (sqlc.narg('after_id')::uuid IS NULL OR a.id > sqlc.narg('after_id')::uuid)
ORDER BY a.id LIMIT @rows::int;

-- name: CreateAccount :exec
INSERT INTO accounts (id, email, password_hash, password_algo, locale, last_login_at)
VALUES (@id, @email, @password_hash, 'argon2id', @locale, now());

-- name: UpdateAccount :one
UPDATE accounts SET status = @status, suspension_reason = @suspension_reason, global_role = @global_role, updated_at = now()
WHERE id = @id RETURNING *;

-- name: UpdateProfile :exec
UPDATE accounts SET email = COALESCE(sqlc.narg('email'), email), locale = COALESCE(sqlc.narg('locale'), locale), updated_at = now()
WHERE id = @id;

-- name: GrantRole :execrows
UPDATE accounts SET global_role = @role::text, updated_at = now() WHERE lower(email) = lower(@email::text);

-- name: SetPassword :exec
UPDATE accounts SET password_hash = @password_hash::text, password_algo = 'argon2id', updated_at = now() WHERE id = @id;

-- name: HoldPassword :one
-- Verrouille le compte si le mot de passe vérifié est toujours le sien.
SELECT id FROM accounts WHERE id = @id AND password_hash = @password_hash::text AND status = 'active' FOR UPDATE;

-- name: RenewLogin :exec
UPDATE accounts SET password_hash = @password_hash::text, password_algo = 'argon2id', last_login_at = now() WHERE id = @id;

-- name: FindLogin :one
-- Un pseudo peut ressembler au courriel d'un autre : le courriel l'emporte.
SELECT a.id, a.password_hash, a.password_algo, a.status
FROM accounts a LEFT JOIN players p ON p.account_id = a.id
WHERE lower(a.email) = lower(@identifier::text) OR lower(p.handle) = lower(@identifier::text)
ORDER BY (lower(a.email) = lower(@identifier::text)) IS TRUE DESC LIMIT 1;

-- name: LockAttempts :exec
-- Une adresse à la fois, jusqu'à la fin de la transaction : des requêtes simultanées ne dépassent pas la limite.
SELECT pg_advisory_xact_lock(hashtextextended(host(@ip::inet), 0));

-- name: PurgeLoginFailures :exec
DELETE FROM login_failures WHERE ip = $1 AND failed_at < now() - interval '1 day';

-- name: CountLoginFailures :one
SELECT count(*) AS total, count(*) FILTER (WHERE identifier = @identifier) AS same,
       COALESCE(ceil(extract(epoch FROM min(failed_at) + @minutes::int * interval '1 minute' - now())), 0)::int AS wait
FROM login_failures WHERE ip = @ip AND failed_at > now() - @minutes::int * interval '1 minute';

-- name: RecordLoginFailure :exec
INSERT INTO login_failures (ip, identifier) VALUES ($1, $2);

-- name: ClearLoginFailures :exec
DELETE FROM login_failures WHERE ip = $1 AND identifier = $2;

-- name: CountRegistrations :one
SELECT count(*) FROM registrations WHERE ip = @ip AND created_at > now() - @minutes::int * interval '1 minute';

-- name: RecordRegistration :exec
INSERT INTO registrations (ip) VALUES ($1);

-- name: ForgetRegistrations :exec
-- Efface les inscriptions qui ne comptent plus, sans attendre une autre requête.
DELETE FROM registrations WHERE id IN (
    SELECT r.id FROM registrations r WHERE r.created_at <= now() - @minutes::int * interval '1 minute' FOR UPDATE SKIP LOCKED);

-- name: SessionIdentity :one
SELECT s.id, s.last_seen_at < now() - interval '5 min' AS stale, a.id AS account_id, a.global_role, p.id AS player_id
FROM sessions s JOIN accounts a ON a.id = s.account_id LEFT JOIN players p ON p.account_id = a.id
WHERE s.token_hash = $1 AND s.expires_at > now() AND a.status = 'active';

-- name: TouchSession :exec
UPDATE sessions SET last_seen_at = now() WHERE id = $1;

-- name: CreateSession :exec
INSERT INTO sessions (id, account_id, token_hash, ip, user_agent, expires_at)
VALUES (@id, @account_id, @token_hash, @ip, @user_agent, @expires_at);

-- name: PurgeSessions :exec
DELETE FROM sessions WHERE account_id = $1 AND expires_at < now();

-- name: DeleteSession :exec
DELETE FROM sessions WHERE id = $1;

-- name: DeleteSessions :exec
DELETE FROM sessions WHERE account_id = @account_id AND id IS DISTINCT FROM sqlc.narg('except')::uuid;

-- name: TokenIdentity :one
SELECT t.id, ('write' = ANY (t.scopes))::boolean AS can_write,
       (t.last_used_at IS NULL OR t.last_used_at < now() - interval '5 min')::boolean AS stale,
       a.id AS account_id, a.global_role, p.id AS player_id
FROM api_tokens t JOIN accounts a ON a.id = t.account_id LEFT JOIN players p ON p.account_id = a.id
WHERE t.token_hash = $1 AND (t.expires_at IS NULL OR t.expires_at > now()) AND a.status = 'active';

-- name: TouchToken :exec
UPDATE api_tokens SET last_used_at = now() WHERE id = $1;

-- name: ListTokens :many
SELECT * FROM api_tokens WHERE account_id = $1 ORDER BY id DESC;

-- name: CreateToken :one
INSERT INTO api_tokens (id, account_id, name, token_hash, scopes, expires_at) VALUES ($1, $2, $3, $4, $5, $6) RETURNING *;

-- name: DeleteToken :execrows
DELETE FROM api_tokens WHERE id = $1 AND account_id = $2;

-- name: DeleteTokens :exec
DELETE FROM api_tokens WHERE account_id = $1;

-- name: DeletePasswordResets :exec
DELETE FROM password_resets WHERE account_id = $1;

-- name: CreatePasswordReset :exec
INSERT INTO password_resets (token_hash, account_id, expires_at) VALUES ($1, $2, $3);

-- name: LockResetAccount :one
-- Le compte d'abord, comme tout changement de mot de passe : l'ordre inverse finirait en interblocage.
SELECT a.id FROM accounts a JOIN password_resets r ON r.account_id = a.id
WHERE r.token_hash = $1 AND a.status = 'active' FOR UPDATE OF a;

-- name: UsePasswordReset :one
UPDATE password_resets SET used_at = now()
WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()
RETURNING account_id;

-- name: VoidPasswordResets :exec
UPDATE password_resets SET used_at = now() WHERE account_id = $1 AND used_at IS NULL;
