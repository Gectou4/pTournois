-- Vérifie que le schéma refuse les données interdites. Tout est annulé à la fin.
\set ON_ERROR_STOP 1
BEGIN;
CREATE FUNCTION pg_temp.u(n int) RETURNS uuid LANGUAGE sql IMMUTABLE AS
$$ SELECT ('0190ffff-0000-7000-8000-' || lpad(n::text, 12, '0'))::uuid $$;

-- Exécute une requête qui doit échouer avec l'état SQL attendu.
CREATE FUNCTION pg_temp.refuse(label text, expected text, stmt text) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    BEGIN
        EXECUTE stmt;
    EXCEPTION WHEN OTHERS THEN
        IF SQLSTATE <> expected THEN
            RAISE EXCEPTION '% : état % reçu, % attendu (%)', label, SQLSTATE, expected, SQLERRM;
        END IF;
        RAISE NOTICE 'ok : %', label;
        RETURN;
    END;
    RAISE EXCEPTION '% : accepté à tort', label;
END $$;

INSERT INTO accounts (id, email) VALUES (pg_temp.u(1), 'A@example.org'), (pg_temp.u(2), NULL), (pg_temp.u(3), NULL);
INSERT INTO players (id, account_id, handle) SELECT pg_temp.u(10 + i), CASE WHEN i < 4 THEN pg_temp.u(i) END, 'j' || i FROM generate_series(1, 6) i;
INSERT INTO games (id, name) VALUES (pg_temp.u(20), 'Jeu de test');
INSERT INTO teams (id, name, tag, owner_player_id) VALUES (pg_temp.u(30), 'Équipe', 'EQ', pg_temp.u(11));
INSERT INTO team_members (id, team_id, player_id) VALUES (pg_temp.u(31), pg_temp.u(30), pg_temp.u(11));
INSERT INTO tournaments (id, slug, name, game_id, participation, ruleset)
SELECT pg_temp.u(40 + i), 'test-' || i, 'Test ' || i, pg_temp.u(20), 'solo', '{}' FROM generate_series(0, 1) i;
INSERT INTO tournament_staff VALUES (pg_temp.u(40), pg_temp.u(1), 'owner');
INSERT INTO entries (id, tournament_id, kind, player_id, display_name)
SELECT pg_temp.u(50 + i), pg_temp.u(CASE WHEN i < 5 THEN 40 ELSE 41 END), 'solo', pg_temp.u(10 + i), 'j' || i FROM generate_series(1, 5) i;
INSERT INTO entry_members (entry_id, tournament_id, player_id) SELECT pg_temp.u(50 + i), pg_temp.u(40), pg_temp.u(10 + i) FROM generate_series(1, 4) i;
INSERT INTO stages (id, tournament_id, position, name, type)
VALUES (pg_temp.u(60), pg_temp.u(40), 1, 'Arbre', 'single_elimination'), (pg_temp.u(61), pg_temp.u(40), 2, 'Ladder', 'ladder');
INSERT INTO stage_groups (id, stage_id, kind) VALUES (pg_temp.u(70), pg_temp.u(60), 'winners'), (pg_temp.u(71), pg_temp.u(61), 'ladder');
INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed)
SELECT pg_temp.u(s), pg_temp.u(50 + i), pg_temp.u(40), i FROM generate_series(1, 4) i, (VALUES (60), (61)) v(s);
INSERT INTO matches (id, stage_id, group_id, key, round, position)
VALUES (pg_temp.u(80), pg_temp.u(60), pg_temp.u(70), 'W-R1-M1', 1, 1), (pg_temp.u(81), pg_temp.u(60), pg_temp.u(70), 'W-R1-M2', 1, 2),
       (pg_temp.u(82), pg_temp.u(60), pg_temp.u(70), 'W-R2-M1', 2, 1);
INSERT INTO match_slots (match_id, stage_id, number, source_type, source_seed, entry_id)
VALUES (pg_temp.u(80), pg_temp.u(60), 1, 'seed', 1, pg_temp.u(51)), (pg_temp.u(80), pg_temp.u(60), 2, 'seed', 4, pg_temp.u(54));
INSERT INTO match_slots (match_id, stage_id, number, source_type, source_match_id)
VALUES (pg_temp.u(82), pg_temp.u(60), 1, 'winner', pg_temp.u(80));
INSERT INTO challenges (id, stage_id, challenger_entry_id, challenged_entry_id, awaiting_entry_id, proposed_for)
VALUES (pg_temp.u(90), pg_temp.u(61), pg_temp.u(51), pg_temp.u(52), pg_temp.u(52), now());

SELECT pg_temp.refuse(label, expected, stmt) FROM (VALUES
('courriel en double, casse ignorée', '23505', $$INSERT INTO accounts (id, email) VALUES (pg_temp.u(99), 'a@EXAMPLE.org')$$),
('pseudo en double, casse ignorée', '23505', $$INSERT INTO players (id, handle) VALUES (pg_temp.u(99), 'J1')$$),
('empreinte sans algorithme', '23514', $$UPDATE accounts SET password_hash = 'x'$$),
('équipe active sans propriétaire', '23514', $$UPDATE teams SET owner_player_id = NULL$$),
('membre en double sans jeu', '23505', $$INSERT INTO team_members (id, team_id, player_id) VALUES (pg_temp.u(99), pg_temp.u(30), pg_temp.u(11))$$),
('deux propriétaires de tournoi', '23505', $$INSERT INTO tournament_staff VALUES (pg_temp.u(40), pg_temp.u(2), 'owner')$$),
('annulation sans motif', '23514', $$UPDATE tournaments SET state = 'cancelled'$$),
('check-in qui finit avant son début', '23514', $$UPDATE tournaments SET check_in_opens_at = now(), check_in_closes_at = now() - interval '1 h'$$),
('participant solo sans joueur', '23514', $$UPDATE entries SET player_id = NULL WHERE id = pg_temp.u(51)$$),
('[4] joueur dans deux rosters', '23505', $$INSERT INTO entry_members (entry_id, tournament_id, player_id) VALUES (pg_temp.u(52), pg_temp.u(40), pg_temp.u(11))$$),
('[3] seed en double', '23505', $$UPDATE stage_entries SET seed = 1 WHERE entry_id = pg_temp.u(52)$$),
('participant d''un autre tournoi', '23503', $$INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed) VALUES (pg_temp.u(60), pg_temp.u(55), pg_temp.u(40), 9)$$),
('[8] place winner sans rencontre source', '23514', $$INSERT INTO match_slots (match_id, stage_id, number, source_type) VALUES (pg_temp.u(82), pg_temp.u(60), 2, 'winner')$$),
('[8] place empty occupée', '23514', $$UPDATE match_slots SET source_type = 'empty', source_seed = NULL WHERE match_id = pg_temp.u(80) AND number = 1$$),
('[9] issue utilisée deux fois', '23505', $$INSERT INTO match_slots (match_id, stage_id, number, source_type, source_match_id) VALUES (pg_temp.u(82), pg_temp.u(60), 2, 'winner', pg_temp.u(80))$$),
('[9] rencontre source d''elle-même', '23514', $$INSERT INTO match_slots (match_id, stage_id, number, source_type, source_match_id) VALUES (pg_temp.u(82), pg_temp.u(60), 2, 'winner', pg_temp.u(82))$$),
('[10] participant face à lui-même', '23505', $$UPDATE match_slots SET entry_id = pg_temp.u(51) WHERE match_id = pg_temp.u(80)$$),
('[12] rencontre terminée sans issue', '23514', $$UPDATE matches SET state = 'completed' WHERE id = pg_temp.u(80)$$),
('source dans une autre étape', '23503', $$UPDATE match_slots SET stage_id = pg_temp.u(61) WHERE match_id = pg_temp.u(82)$$),
('forfait automatique sans forfait', '23514', $$UPDATE match_slots SET auto_forfeit = true WHERE match_id = pg_temp.u(80) AND number = 1$$),
('défi croisé déjà ouvert', '23505', $$INSERT INTO challenges (id, stage_id, challenger_entry_id, challenged_entry_id, awaiting_entry_id, proposed_for) VALUES (pg_temp.u(99), pg_temp.u(61), pg_temp.u(52), pg_temp.u(51), pg_temp.u(51), now())$$),
('défi contre soi-même', '23514', $$INSERT INTO challenges (id, stage_id, challenger_entry_id, challenged_entry_id, awaiting_entry_id, proposed_for) VALUES (pg_temp.u(99), pg_temp.u(61), pg_temp.u(53), pg_temp.u(53), pg_temp.u(53), now())$$),
('défi accepté sans rencontre', '23514', $$UPDATE challenges SET state = 'accepted'$$)
) AS t (label, expected, stmt);
ROLLBACK;
