<?php

declare(strict_types=0);

// Remplit une base phpTournois jetable. Les arbres avancent grâce au vrai code du legacy
// (calcul_finales), pour ne pas tester l'import contre nos propres formules.

error_reporting(E_ERROR);
chdir('/legacy');
$_SERVER['PHP_SELF'] = 'seed';
require 'db/mysql.inc.php';
require 'include/security.inc.php';
require 'include/functions.inc.php';

$dbprefix = 'phpt_';
$db = new database('mysql', 'root', 'root', 'phptournois', 3306);
$db->debug(0);
$db->connect();

function q(string $sql): mixed
{
    global $db;
    $result = $db->query($sql);
    if ($result === false) {
        fwrite(STDERR, $db->getError() . "\n$sql\n");
        exit(1);
    }
    return $result;
}

/** @param array<string, mixed> $row */
function put(string $table, array $row): void
{
    $values = array_map(fn($v): string => $v === null ? 'NULL' : "'" . addslashes((string) $v) . "'", $row);
    q("INSERT INTO phpt_$table (`" . implode('`,`', array_keys($row)) . '`) VALUES (' . implode(',', $values) . ')');
}

function dernier(): int
{
    return (int) q('SELECT LAST_INSERT_ID() AS id')->fetch_object()->id;
}

require 'db/g4.php';
foreach (explode(';', $req) as $sql) {
    if (trim($sql) !== '') {
        q($sql);
    }
}
mt_srand(2005);
$t0 = 1_100_000_000;

// ── Comptes : 40 joueurs, 12 équipes ───────────────────────────────────────
q('DELETE FROM phpt_joueurs WHERE id > 0');
$special = [
    1 => ['pseudo' => 'admin', 'grade' => 'abz', 'passwd' => phpt_password_hash(addslashes("l'admin")), 'langue' => 'francais'],
    2 => ['pseudo' => 'JÃ©rÃ´me', 'passwd' => md5(addslashes("mot'de passe")), 'email' => 'double@example.org', 'datelogin' => $t0],
    3 => ['pseudo' => 'Zo&eacute;', 'grade' => 'zt', 'email' => 'Double@example.org', 'datelogin' => $t0 + 9],
    4 => ['pseudo' => 'banni', 'grade' => 'a', 'sanction' => 'Triche à répétition', 'passwd' => password_hash('x', PASSWORD_BCRYPT)],
    5 => ['pseudo' => 'sans-mdp', 'passwd' => '', 'email' => 'pas une adresse', 'langue' => 'english'],
    6 => ['pseudo' => 'Élodie €', 'grade' => 'zj', 'steam' => 'STEAM_0:1:42'],
];
for ($i = 1; $i <= 40; $i++) {
    put('joueurs', ($special[$i] ?? []) + ['id' => $i, 'pseudo' => "joueur$i", 'email' => "j$i@example.org", 'origine' => $i % 7 ? 'FR' : 'be',
        'passwd' => md5("p$i"), 'grade' => 'z', 'dateinscription' => $t0 + $i, 'datelogin' => 0]);
}
$jeu = 90;
put('jeux', ['id' => $jeu, 'nom' => 'Quake III Arena', 'sigle' => 'Q3A', 'icone' => 'q3a.gif']);
put('maps', ['nom' => 'q3dm17', 'jeux' => $jeu]);
q('DELETE FROM phpt_equipes');
for ($e = 1; $e <= 12; $e++) {
    put('equipes', ['id' => $e, 'nom' => $e === 1 ? 'Les Ã‰toiles' : ($e === 12 ? 'Fantôme' : "Équipe $e"), 'tag' => "T$e", 'manager' => $e === 11 ? 999 : ($e === 12 ? null : 3 * $e), 'dateinscription' => $t0]);
    if ($e < 12) {
        put('appartient', ['joueur' => 3 * $e, 'equipe' => $e, 'jeux' => 1, 'status' => 1]);
        put('appartient', ['joueur' => 3 * $e + 1, 'equipe' => $e, 'jeux' => $jeu, 'status' => 3]);
        put('appartient', ['joueur' => 3 * $e + 2, 'equipe' => $e, 'jeux' => $jeu, 'status' => 5]);
    }
}
put('appartient', ['joueur' => 777, 'equipe' => 2, 'jeux' => 1, 'status' => 3]);

// ── Tournois ───────────────────────────────────────────────────────────────
/** @param array<string, mixed> $options @param list<int> $who */
function tournoi(int $id, array $options, array $who): void
{
    global $jeu, $t0;
    put('tournois', $options + ['id' => $id, 'nom' => "Coupe d'été n° $id", 'jeux' => $jeu, 'status' => 'T', 'places' => count($who)]);
    foreach ($who as $i => $p) {
        put('participe', ['tournois' => $id, 'equipe' => $p, 'poule' => $options['type'] === 'E' ? null : $i % $options['poules'] + 1, 'status' => 'P', 'seed' => $i + 1, 'date' => $t0]);
    }
    put('administre', ['tournois' => $id, 'joueur' => 3]);
}

/** @param list<array{int, int}> $scores */
function joue(int $match, array $scores, ?string $forfait = null): void
{
    global $t0;
    foreach ($scores as [$a, $b]) {
        put('manches', ['matchi' => $match, 'map' => 'q3dm17', 'score1' => $a, 'score2' => $b, 'status' => 'T']);
    }
    q("UPDATE phpt_matchs SET status = 'T', up = " . ($t0 + $match) . ', statusequipe = ' . ($forfait ? "'$forfait'" : 'NULL') . " WHERE id = $match");
    calcul_finales($match);
}

/** Crée les matchs vides d'un arbre, comme le legacy à la création du tournoi. */
function arbre(int $id, int $winner, int $looser, bool $double, array $premier): void
{
    global $s_tournois, $modeelimination_tournois, $nb_finales_winner_tournois, $nb_finales_looser_tournois, $t0;
    [$s_tournois, $modeelimination_tournois, $nb_finales_winner_tournois, $nb_finales_looser_tournois] = [$id, $double ? 'D' : 'S', $winner, $looser];
    for ($f = $winner; $f >= 1; $f = intdiv($f, 2)) {
        for ($n = 1; $n <= $f; $n++) {
            [$a, $b] = $f === $winner ? $premier[$n - 1] : [0, 0];
            put('matchs', ['tournois' => $id, 'type' => 'W', 'finale' => $f, 'numero' => $n, 'equipe1' => $a, 'equipe2' => $b, 'date' => $t0]);
        }
    }
    if ($double) {
        for ($f = intdiv($looser, 2); $f >= 1; $f = intdiv($f, 2)) {
            for ($n = 1; $n <= 2 * $f; $n++) {
                put('matchs', ['tournois' => $id, 'type' => 'L', 'finale' => $f, 'numero' => $n]);
            }
        }
        put('matchs', ['tournois' => $id, 'type' => 'W', 'finale' => 0, 'numero' => 1]);
    }
}

/** Joue les matchs dont les deux places sont connues ; $arret : nombre de matchs joués au plus. */
function deroule(int $id, int $manches, int $arret = PHP_INT_MAX): int
{
    for ($joues = 0; $joues < $arret; $joues++) {
        $m = q("SELECT * FROM phpt_matchs WHERE tournois = $id AND type <> 'P' AND status <> 'T' AND (equipe1 > 0 AND equipe2 > 0) ORDER BY id LIMIT 1")->fetch_object();
        if (!$m) {
            break;
        }
        $scores = [];
        for ($i = 0; $i < $manches; $i++) {
            $gagne = $i === 0 ? mt_rand(0, 1) : $gagne;
            $scores[] = $gagne ? [mt_rand(6, 10), mt_rand(0, 5)] : [mt_rand(0, 5), mt_rand(6, 10)];
        }
        joue((int) $m->id, $scores);
    }
    return $joues;
}

$paires = fn(array $who): array => array_chunk($who, 2);

// 1 : poules puis finales, équipes, sommes de scores. Le forfait 7-3 gagné par le camp au score inférieur déclenche l'erreur legacy.
tournoi(1, ['type' => 'T', 'poules' => 2, 'winner' => 2, 'modeequipe' => 'E', 'modematchscore' => 'F'], range(1, 8));
foreach ([[1, 3, 5, 7], [2, 4, 6, 8]] as $p => $t) {
    foreach ([[0, 1, 1], [2, 3, 1], [0, 2, 2], [1, 3, 2], [0, 3, 3], [1, 2, 3]] as $k => [$a, $b, $tour]) {
        put('matchs', ['tournois' => 1, 'type' => 'P', 'poule' => $p + 1, 'tour' => $tour, 'equipe1' => $t[$a], 'equipe2' => $t[$b], 'date' => $t0]);
        $m = dernier();
        joue($m, match (true) { $p === 0 && $k === 0 => [[7, 3]], $p === 1 && $k === 1 => [[4, 4]], default => [[9 - $a, 4 + $b % 2 - $b]] }, $p === 0 && $k === 0 ? 'F1' : null);
    }
}
arbre(1, 2, 2, false, [[1, 4], [2, 3]]);
deroule(1, 1);
// 2 : 16 joueurs, double élimination partielle (repêchage à partir des quarts), 3 manches puis total.
tournoi(2, ['type' => 'E', 'winner' => 8, 'looser' => 4, 'elimination' => 'D', 'modeequipe' => 'J', 'modematchscore' => 'RF', 'manchesmax' => 3], range(11, 26));
arbre(2, 8, 4, true, $paires(range(11, 26)));
deroule(2, 3);
// 3 : double élimination complète en cours, avec une disqualification.
tournoi(3, ['type' => 'E', 'winner' => 4, 'looser' => 4, 'elimination' => 'D', 'modeequipe' => 'E', 'modematchscore' => 'R', 'status' => 'F', 'modescore' => 'J'], range(1, 8));
arbre(3, 4, 4, true, $paires(range(1, 8)));
q("UPDATE phpt_participe SET status = 'D' WHERE tournois = 3 AND equipe = 8");
joue((int) q("SELECT id FROM phpt_matchs WHERE tournois = 3 AND finale = 4 AND numero = 4")->fetch_object()->id, [], 'D2');
deroule(3, 1, 3);
$m = (int) q("SELECT id FROM phpt_matchs WHERE tournois = 3 AND status <> 'T' AND equipe1 > 0 AND equipe2 > 0 LIMIT 1")->fetch_object()->id;
q("UPDATE phpt_matchs SET status = 'V' WHERE id = $m");
put('manches_report', ['id' => 5001, 'matchi' => $m, 'equipe' => 1, 'score1' => 10, 'score2' => 4]);
// 4 : arbre simple de 5 joueurs, donc 3 places vides.
tournoi(4, ['type' => 'E', 'winner' => 4, 'elimination' => 'S', 'modeequipe' => 'J', 'modematchscore' => 'R'], [2, 6, 7, 8, 9]);
arbre(4, 4, 4, false, [[2, 0], [9, 8], [7, 0], [6, 0]]);
foreach ([1, 3, 4] as $n) {
    joue((int) q("SELECT id FROM phpt_matchs WHERE tournois = 4 AND finale = 4 AND numero = $n")->fetch_object()->id, [], 'F2');
}
deroule(4, 1);
// 5 : inscriptions ouvertes. 6 : taille impossible. 7 : poule unique terminée.
tournoi(5, ['type' => 'C', 'poules' => 1, 'modeequipe' => 'J', 'status' => 'I'], [2, 3]);
tournoi(6, ['type' => 'E', 'winner' => 3, 'modeequipe' => 'J', 'status' => 'F'], [2, 3]);
tournoi(7, ['type' => 'C', 'poules' => 1, 'modeequipe' => 'J', 'modematchscore' => 'R'], [31, 32, 33]);
foreach ([[31, 32, 1], [32, 33, 2], [31, 33, 3]] as [$a, $b, $tour]) {
    put('matchs', ['tournois' => 7, 'type' => 'P', 'poule' => 1, 'tour' => $tour, 'equipe1' => $a, 'equipe2' => $b]);
    joue(dernier(), [[1, 5]]);
}
put('matchs', ['tournois' => 7, 'type' => 'O', 'equipe1' => 31, 'equipe2' => 32]);

// 8 : le vainqueur par forfait au score inférieur (12) reçoit 3 + 1 points dans le legacy et passe devant 13.
tournoi(8, ['type' => 'C', 'poules' => 1, 'modeequipe' => 'J'], [11, 12, 13]);
foreach ([[11, 12, 1, [7, 3], 'F1'], [13, 12, 2, [9, 1], null], [11, 13, 3, [5, 4], null]] as [$a, $b, $tour, $score, $forfait]) {
    put('matchs', ['tournois' => 8, 'type' => 'P', 'poule' => 1, 'tour' => $tour, 'equipe1' => $a, 'equipe2' => $b]);
    joue(dernier(), [$score], $forfait);
}

// 9 : finales en 2 manches, une seule place annoncée ; forfait après une première manche jouée.
tournoi(9, ['type' => 'E', 'winner' => 1, 'modeequipe' => 'J', 'modematchscore' => 'R', 'manchesmax' => 2, 'places' => 1], [31, 32]);
arbre(9, 1, 1, false, [[31, 32]]);
joue(dernier(), [[8, 2], [0, 0]], 'F1');

// ── Ladders ────────────────────────────────────────────────────────────────
put('ladder_data', ['id' => 1, 'ladder_name' => 'Ladder solo', 'ladder_type' => '1', 'jeux' => 'q3a.gif', 'maps' => '', 'def_pts' => 1000]);
put('ladder_data', ['id' => 2, 'ladder_name' => 'Ladder équipe', 'ladder_type' => '2', 'jeux' => 'inconnu.gif', 'maps' => '', 'def_pts' => 500, 'close' => 1]);
$part = ['name' => ''];
foreach ([[1, 1210, 2, 0], [1, 990, 6, 0], [1, 1000, 7, 0], [1, 950, 2, 0], [2, 530, 3, 1], [2, 470, 6, 2]] as [$l, $pts, $j, $t]) {
    put('lad_part', ['ladder_id' => $l, 'pts' => $pts, 'joueur_id' => $j, 'teamid' => $t] + $part);
}
$match = ['ladder_name' => '', 'date_up' => $t0 + 99];
foreach ([[1, 2, 6, 15, 9, 'V', '01/02/05-21:03'], [1, 6, 7, 3, 3, 'V', 'n importe'], [1, 7, 2, 0, 0, 'D', '31/12/2005-20:00'], [1, 2, 7, 0, 0, 'D', '30/12/05-20:00'],
    [1, 6, 2, 0, 0, 'B', '29/12/05-20:00'], [1, 6, 888, 1, 0, 'V', '1/1/05-10:00']] as [$l, $a, $b, $s1, $s2, $v, $d]) {
    put('ladder_match', ['ladder_id' => $l, 'j1' => $a, 'j2' => $b, 's1' => $s1, 's2' => $s2, 'valide' => $v, 'date' => $d] + $match);
}
put('ladder_match', ['ladder_id' => 2, 'j1' => 3, 'j2' => 6, 't1_id' => 1, 't2_id' => 2, 's1' => 2, 's2' => 5, 'valide' => 'V', 'date' => '2/3/06-18:30'] + $match);
echo "base legacy prête\n";
