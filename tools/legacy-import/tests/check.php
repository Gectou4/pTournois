<?php

declare(strict_types=1);

// Compare la base importée à la base legacy de test.
$my = new PDO('mysql:host=mysql;dbname=phptournois;charset=utf8mb4', 'root', 'root');
$pg = new PDO('pgsql:host=pg;dbname=ptournois', 'ptournois', 'ptournois', [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
$failures = $checks = 0;

function same(string $what, mixed $expected, mixed $actual): void
{
    global $failures, $checks;
    $checks++;
    if ($expected != $actual) {
        $failures++;
        printf("ÉCHEC %s\n  attendu %s\n  obtenu  %s\n", $what, json_encode($expected, JSON_UNESCAPED_UNICODE), json_encode($actual, JSON_UNESCAPED_UNICODE));
    }
}
$one = fn(string $sql): mixed => $pg->query($sql)->fetchColumn();
$all = fn(string $sql, int $mode = PDO::FETCH_NUM): array => $pg->query($sql)->fetchAll($mode);
$old = fn(string $sql): array => $my->query($sql)->fetchAll(PDO::FETCH_NUM);

// Comptes et textes
same('joueurs', 40, $one('SELECT count(*) FROM players'));
same('textes réparés', ['Jérôme', 'Zoé', 'Élodie €'], $all("SELECT handle FROM players JOIN legacy_ids l ON l.id = players.id AND entity = 'joueurs' WHERE legacy_id IN ('2', '3', '6') ORDER BY legacy_id::int", PDO::FETCH_COLUMN));
same('équipe réparée', 1, $one("SELECT count(*) FROM teams WHERE name = 'Les Étoiles'"));
$account = fn(int $id): array => $pg->query("SELECT email, password_algo, global_role, status, suspension_reason, locale, password_hash FROM accounts JOIN legacy_ids l USING (id) WHERE entity = 'joueurs.compte' AND legacy_id = '$id'")->fetch(PDO::FETCH_ASSOC);
same('admin', ['argon2id', 'admin', 'active'], [$account(1)['password_algo'], $account(1)['global_role'], $account(1)['status']]);
same('argon2id vérifiable', true, password_verify("l'admin", $account(1)['password_hash']));
same('MD5 conservé', ['legacy_md5', md5(addslashes("mot'de passe"))], [$account(2)['password_algo'], $account(2)['password_hash']]);
same('courriel en double', [null, 'Double@example.org'], [$account(2)['email'], $account(3)['email']]);
same('banni', ['suspended', null, 'Triche à répétition'], [$account(4)['status'], $account(4)['global_role'], $account(4)['suspension_reason']]);
same('sans mot de passe', [null, null, 'en'], [$account(5)['password_hash'], $account(5)['email'], $account(5)['locale']]);
same('équipe sans membre archivée', 1, $one("SELECT count(*) FROM teams WHERE name = 'Fantôme' AND archived_at IS NOT NULL AND owner_player_id IS NULL"));
same('équipes sans propriétaire', 1, $one('SELECT count(*) FROM teams WHERE owner_player_id IS NULL'));

// Chaque match : occupants, manches et issue identiques à la source
$matches = $pg->query("SELECT l.legacy_id, m.id, m.key, m.state, m.outcome, s.name AS stage FROM matches m JOIN legacy_ids l ON l.id = m.id AND l.entity = 'matchs' JOIN stages s ON s.id = m.stage_id")->fetchAll(PDO::FETCH_ASSOC);
same('matchs importés', $old("SELECT count(*) FROM phpt_matchs WHERE type IN ('P', 'W', 'L')")[0][0], count($matches));
foreach ($matches as $m) {
    [$a, $b, $tournament, $status] = $old("SELECT equipe1, equipe2, tournois, status FROM phpt_matchs WHERE id = {$m['legacy_id']}")[0];
    $who = $pg->query("SELECT coalesce(l.legacy_id, '0') FROM match_slots s LEFT JOIN legacy_ids l ON l.id = s.entry_id AND l.entity = 'participe.$tournament' WHERE match_id = '{$m['id']}' ORDER BY number")->fetchAll(PDO::FETCH_COLUMN);
    same("occupants du match {$m['legacy_id']} ({$m['key']})", [$a, $b], $who);
    $games = $pg->query("SELECT string_agg(value::text, '-' ORDER BY slot) FROM game_results WHERE match_id = '{$m['id']}' GROUP BY game_number ORDER BY game_number")->fetchAll(PDO::FETCH_COLUMN);
    $source = array_map(fn(array $r): string => "$r[0]-$r[1]", $old("SELECT score1, score2 FROM phpt_manches WHERE matchi = {$m['legacy_id']} ORDER BY id"));
    same("manches du match {$m['legacy_id']}", match ($m['outcome']) { 'played' => $source, 'forfeit' => array_values(array_diff($source, ['0-0'])), default => [] }, $games);
    if ($status === 'T') {
        same("match {$m['legacy_id']} terminé", 'completed', $m['state']);
    }
}

// Arbres : le vainqueur est celui de la dernière rencontre legacy
foreach ([1 => 1, 2 => 0, 4 => 1] as $t => $finale) {
    [$a, $b, $s1, $s2] = $old("SELECT equipe1, equipe2, SUM(score1), SUM(score2) FROM phpt_matchs m JOIN phpt_manches n ON n.matchi = m.id WHERE tournois = $t AND type = 'W' AND finale = $finale GROUP BY m.id")[0];
    same("vainqueur du tournoi $t", $s1 > $s2 ? $a : $b, $one("SELECT legacy_id FROM entries e JOIN legacy_ids l ON l.id = e.id WHERE entity = 'participe.$t' AND final_rank = 1"));
}
same('rangs du tournoi 2', range(1, 16), $all("SELECT final_rank FROM entries e JOIN legacy_ids l ON l.id = e.id WHERE entity = 'participe.2' ORDER BY 1", PDO::FETCH_COLUMN));
same('repêchage du tournoi 2', '2', $one("SELECT config->>'losers_from_round' FROM stages s JOIN legacy_ids l ON l.id = s.tournament_id WHERE entity = 'tournois' AND legacy_id = '2'"));
same('paliers du tournoi 2', [[1, 1], [2, 2], [3, 3], [4, 4], [5, 6], [7, 8], [9, 16]], $all("SELECT DISTINCT placement_from, placement_to FROM stage_standings t JOIN legacy_ids l ON l.id = t.entry_id WHERE entity = 'participe.2' ORDER BY 1"));
same('byes du tournoi 4', 3, $one("SELECT count(*) FROM matches m JOIN stages s ON s.id = m.stage_id JOIN legacy_ids l ON l.id = s.tournament_id WHERE entity = 'tournois' AND legacy_id = '4' AND outcome = 'bye'"));
same('sources explicites', 0, $one("SELECT count(*) FROM match_slots WHERE (source_type IN ('winner', 'loser')) <> (source_match_id IS NOT NULL)"));
same('source = place attendue', 0, $one("SELECT count(*) FROM match_slots s JOIN match_slots o ON o.match_id = s.source_match_id AND o.entry_id = s.entry_id WHERE s.source_type = 'winner' AND o.result IS DISTINCT FROM 'win' AND EXISTS (SELECT 1 FROM matches m WHERE m.id = o.match_id AND outcome <> 'bye')"));
same('places déplacées par l’import dans les arbres', 0, $one("SELECT count(*) FROM match_slots s JOIN matches m ON m.id = s.match_id WHERE m.round > 1 AND m.key ~ '^[WF]' AND s.source_type = 'entry'"));
same('disqualification', ['disqualified', 'forfeit'], $pg->query("SELECT e.state, m.outcome FROM entries e JOIN legacy_ids l ON l.id = e.id AND entity = 'participe.3' AND legacy_id = '8' JOIN match_slots s ON s.entry_id = e.id AND s.forfeited JOIN matches m ON m.id = s.match_id WHERE m.key LIKE 'W-R1%'")->fetch(PDO::FETCH_NUM));
same('score déclaré', [[1, '[{"values": [10, 4]}]']], $all('SELECT slot, games::text FROM score_reports'));
// Poule du tournoi 7 : 32 bat 31, 33 bat 32, 33 bat 31 ; barème 3/2/1/0
same('poule du tournoi 7', [['33', 1, '6'], ['32', 2, '4'], ['31', 3, '2']], $all("SELECT l.legacy_id, t.rank, t.stats->>'points' FROM stage_standings t JOIN legacy_ids l ON l.id = t.entry_id AND entity = 'participe.7' ORDER BY rank"));
same('poule du tournoi 8, forfait compté une fois', [['13', 1, '4'], ['12', 2, '4'], ['11', 3, '3']], $all("SELECT l.legacy_id, t.rank, t.stats->>'points' FROM stage_standings t JOIN legacy_ids l ON l.id = t.entry_id AND entity = 'participe.8' ORDER BY rank"));
same('forfait 7-3 du tournoi 1 : le score ne compte pas', ['forfeit', 'loss', 'win'], $pg->query("SELECT m.outcome, a.result, b.result FROM matches m JOIN stages s ON s.id = m.stage_id JOIN legacy_ids l ON l.id = s.tournament_id AND entity = 'tournois' AND legacy_id = '1' JOIN match_slots a ON a.match_id = m.id AND a.number = 1 JOIN match_slots b ON b.match_id = m.id AND b.number = 2 WHERE m.key = 'G1-R1-M1'")->fetch(PDO::FETCH_NUM));

same('forfait sur 2 manches', [[0, false], [2, true]], $all("SELECT s.score, s.result = 'win' FROM match_slots s JOIN legacy_ids l ON l.id = s.entry_id AND entity = 'participe.9' ORDER BY number"));
same('manches du tournoi 9 rendues impaires', ['3', 2], $pg->query("SELECT s.config->>'best_of', t.capacity FROM stages s JOIN tournaments t ON t.id = s.tournament_id JOIN legacy_ids l ON l.id = t.id WHERE entity = 'tournois' AND legacy_id = '9'")->fetch(PDO::FETCH_NUM));

// Ladders
same('cotes reprises', [['1', '2', 1210], ['1', '6', 990], ['1', '7', 1000], ['2', '1', 530], ['2', '2', 470]], $all("SELECT right(entity, 1), legacy_id, rating FROM ladder_ratings r JOIN legacy_ids l ON l.id = r.entry_id ORDER BY 1, 2"));
same('matchs de ladder hors cote', [['completed', false, 3], ['ready', true, 1]], $all("SELECT state, rated, count(*) FROM matches WHERE key LIKE 'D-M%' GROUP BY 1, 2 ORDER BY 1"));
same('date du ladder', '2005-02-01 21:03:00', $one("SELECT to_char(scheduled_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') FROM matches m JOIN legacy_ids l USING (id) WHERE entity = 'ladder_match' AND legacy_id = '1'"));
same('défis', [['accepted', 1], ['proposed', 1]], $all('SELECT state, count(*) FROM challenges GROUP BY 1 ORDER BY 1'));

echo "$checks contrôles, $failures échec(s)\n";
exit($failures ? 1 : 0);
