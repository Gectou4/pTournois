-- Jeux et préréglages fournis (contract/domain.md, § 8). Rejouable sans doublon.
INSERT INTO games (id, name, abbreviation) VALUES
    ('01900000-0000-7000-8000-000000000001', 'Counter-Strike 2', 'CS2'),
    ('01900000-0000-7000-8000-000000000002', 'Warcraft III', 'W3'),
    ('01900000-0000-7000-8000-000000000003', 'StarCraft II', 'SC2'),
    ('01900000-0000-7000-8000-000000000004', 'Dota 2', 'DOTA2'),
    ('01900000-0000-7000-8000-000000000005', 'Trackmania', 'TM')
ON CONFLICT DO NOTHING;

INSERT INTO game_options (id, game_id, kind, name)
SELECT ('01900000-0000-7000-8001-' || lpad(o.n::text, 12, '0'))::uuid, g.id, 'race', o.name
FROM (VALUES (1, 'Warcraft III', 'Humains'), (2, 'Warcraft III', 'Orcs'), (3, 'Warcraft III', 'Morts-vivants'),
             (4, 'Warcraft III', 'Elfes de la nuit'), (5, 'Warcraft III', 'Aléatoire'),
             (6, 'StarCraft II', 'Terran'), (7, 'StarCraft II', 'Zerg'), (8, 'StarCraft II', 'Protoss'),
             (9, 'StarCraft II', 'Aléatoire')) AS o (n, game, name)
JOIN games g ON g.name = o.game
ON CONFLICT DO NOTHING;

INSERT INTO presets (id, game_id, name, participation, ruleset, stages)
SELECT ('01900000-0000-7000-8002-' || lpad(p.n::text, 12, '0'))::uuid, g.id, p.name, p.participation, p.ruleset::jsonb, p.stages::jsonb
FROM (VALUES
(1, 'Counter-Strike 2', 'Counter-Strike 2', 'team',
 '{"structure":"duel","roster_size":5,"substitutes":1,"best_of":3,"decision":"games","result_unit":"score","option_kind":"none","veto":["ban_a","ban_b","pick_a","pick_b","ban_a","ban_b","decider"],"confirmation":"opponent","evidence_required":false}',
 '[{"name":"Suisse","type":"swiss","config":{"wins_to_advance":3,"losses_to_eliminate":3,"best_of":1,"best_of_decisive":3},"qualification":{"all_advanced":true}},{"name":"Phase finale","type":"single_elimination","config":{"best_of":3}}]'),
(2, 'Warcraft III', 'Warcraft III', 'solo',
 '{"structure":"duel","roster_size":1,"substitutes":0,"best_of":3,"decision":"games","result_unit":"score","option_kind":"race","confirmation":"opponent","evidence_required":false}',
 '[{"name":"Poules","type":"round_robin","config":{"groups":4,"best_of":3},"qualification":{"per_group":2,"best_next":0,"avoid_same_group":true}},{"name":"Phase finale","type":"double_elimination","config":{"best_of":3,"best_of_overrides":[{"bracket":"final","best_of":5}]}}]'),
(3, 'StarCraft II', 'StarCraft II', 'solo',
 '{"structure":"duel","roster_size":1,"substitutes":0,"best_of":3,"decision":"games","result_unit":"score","option_kind":"race","confirmation":"opponent","evidence_required":false}',
 '[{"name":"Poules","type":"round_robin","config":{"groups":4,"best_of":3},"qualification":{"per_group":2,"best_next":0,"avoid_same_group":true}},{"name":"Phase finale","type":"double_elimination","config":{"best_of":3,"best_of_overrides":[{"bracket":"final","best_of":5}]}}]'),
(4, 'Dota 2', 'Dota 2', 'team',
 '{"structure":"duel","roster_size":5,"substitutes":2,"best_of":3,"decision":"games","result_unit":"score","option_kind":"hero","confirmation":"opponent","evidence_required":false}',
 '[{"name":"Poules","type":"round_robin","config":{"groups":2,"best_of":2},"qualification":{"per_group":4,"best_next":0,"avoid_same_group":true}},{"name":"Phase finale","type":"double_elimination","config":{"best_of":3,"best_of_overrides":[{"bracket":"final","best_of":5}]}}]'),
(5, 'Trackmania', 'Trackmania', 'solo',
 '{"structure":"ffa","roster_size":1,"substitutes":0,"best_of":1,"decision":"aggregate","result_unit":"time","option_kind":"none","confirmation":"referee","evidence_required":false}',
 '[{"name":"Qualifications","type":"ffa_points","config":{"heat_size":8,"points_table":[10,8,6,5,4,3,2,1],"rounds":[{"games":5}]},"qualification":{"per_group":16,"best_next":0,"avoid_same_group":false}},{"name":"Finale","type":"ffa_points","config":{"heat_size":16,"points_table":[25,20,16,13,11,10,9,8,7,6,5,4,3,2,1],"rounds":[{"games":7}]}}]'),
(6, NULL, 'Coop contre le jeu', 'coop',
 '{"structure":"score_attack","roster_size":3,"substitutes":0,"best_of":1,"decision":"aggregate","result_unit":"score","option_kind":"none","confirmation":"referee","evidence_required":true}',
 '[{"name":"Épreuve","type":"ffa_points","config":{"heat_size":64,"points_table":[1],"rounds":[{"games":1}]}}]'),
(7, NULL, 'Ladder permanent', 'solo',
 '{"structure":"duel","roster_size":1,"substitutes":0,"best_of":1,"decision":"games","result_unit":"score","option_kind":"none","confirmation":"opponent","evidence_required":false}',
 '[{"name":"Ladder","type":"ladder","config":{"rating_system":"elo","initial_rating":1000,"k_factor":32}}]')
) AS p (n, game, name, participation, ruleset, stages)
LEFT JOIN games g ON g.name = p.game
ON CONFLICT DO NOTHING;
