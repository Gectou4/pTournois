-- Comptes nécessaires aux scénarios. Base de test uniquement : les mots de passe sont publics.
-- admin@conformite.test et oubli@conformite.test : « conformite-admin ». Les comptes « ancien » : « l'ancien mot » (ADR 0007).
INSERT INTO accounts (id, email, password_hash, password_algo, global_role) VALUES
    ('01990000-0000-7000-8000-00000000c001', 'admin@conformite.test', '$argon2id$v=19$m=65536,t=4,p=1$Vi5BM2g3OTVqT2EwQTJaUA$qY8oJ1Pv9l05NAGqOIi+3VNzOLrTN9TBY+xj+we22aw', 'argon2id', 'admin'),
    ('01990000-0000-7000-8000-00000000c002', 'ancien-md5@conformite.test', '585709b2ca4e4489fdf2e3e5a9aeffca', 'legacy_md5', NULL),
    ('01990000-0000-7000-8000-00000000c003', 'ancien-argon@conformite.test', '$argon2id$v=19$m=65536,t=4,p=1$bHJjL2VQdTloY3pOWkhwZw$d7Jhm2HG+Xc1QKWLErVZpQgOXVeHbN0xdAqxxutaarU', 'argon2id', NULL),
    ('01990000-0000-7000-8000-00000000c004', 'oubli@conformite.test', '$argon2id$v=19$m=65536,t=4,p=1$Vi5BM2g3OTVqT2EwQTJaUA$qY8oJ1Pv9l05NAGqOIi+3VNzOLrTN9TBY+xj+we22aw', 'argon2id', NULL)
ON CONFLICT (id) DO UPDATE SET password_hash = excluded.password_hash, password_algo = excluded.password_algo;
INSERT INTO players (id, account_id, handle) VALUES
    ('01990000-0000-7000-8000-00000000d001', '01990000-0000-7000-8000-00000000c001', 'conformite-admin'),
    ('01990000-0000-7000-8000-00000000d002', '01990000-0000-7000-8000-00000000c002', 'conformite-md5'),
    ('01990000-0000-7000-8000-00000000d003', '01990000-0000-7000-8000-00000000c003', 'conformite-argon'),
    ('01990000-0000-7000-8000-00000000d004', '01990000-0000-7000-8000-00000000c004', 'conformite-oubli')
ON CONFLICT (id) DO NOTHING;
-- Code de réinitialisation à usage unique : recharger ce fichier le rend de nouveau valable.
INSERT INTO password_resets (token_hash, account_id, expires_at) VALUES
    (sha256('conformite-code-de-reinitialisation'), '01990000-0000-7000-8000-00000000c004', now() + interval '1 day')
ON CONFLICT (token_hash) DO UPDATE SET expires_at = excluded.expires_at, used_at = NULL;
