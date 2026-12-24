<?php

declare(strict_types=1);

final class Importer
{
    private const string EMPTY = 'empty';
    /** @var array<string, string> icône => jeu, pour les ladders */
    private array $gameByIcon = [];
    /** @var array<string, string> « jeu|carte » => id */
    private array $maps = [];
    /** @var array<string, true> */
    private array $taken = [];
    /** @var array<string, list<string>> joueurs actifs par équipe legacy */
    private array $teamPlayers = [];
    private string $now;

    public function __construct(
        private readonly PDO $source,
        private readonly Target $target,
        private readonly Report $report,
        private readonly string $prefix,
    ) {
        $this->now = gmdate('Y-m-d\TH:i:s\Z');
    }

    public function run(): void
    {
        $this->loadExisting();
        $this->games();
        $this->players();
        $this->teams();
        $points = $this->rows('SELECT poulewin, poulenull, pouleloose, poulefor FROM {config} LIMIT 1')[0]
            ?? ['poulewin' => 3, 'poulenull' => 2, 'pouleloose' => 1, 'poulefor' => 0];
        foreach ($this->rows('SELECT * FROM {tournois} ORDER BY id') as $row) {
            $this->tournament($row, array_map(intval(...), $points));
        }
        foreach ($this->rows('SELECT * FROM {ladder_data} ORDER BY id') as $row) {
            $this->ladder($row);
        }
    }

    // ── Outils ──────────────────────────────────────────────────────────────

    /** @return list<array<string, mixed>> « {table} » reçoit le préfixe */
    private function rows(string $sql, mixed ...$params): array
    {
        $statement = $this->source->prepare((string) preg_replace('/\{(\w+)\}/', "`{$this->prefix}$1`", $sql));
        $statement->execute($params);
        return $statement->fetchAll();
    }

    private function text(?string $value): string
    {
        $clean = Text::clean($value);
        if ($value !== null && $clean !== trim($value)) {
            $this->report->count('textes réparés (encodage, entités)');
        }
        return $clean;
    }

    private function date(mixed $timestamp): ?string
    {
        return (int) $timestamp > 0 ? gmdate('Y-m-d\TH:i:s\Z', (int) $timestamp) : null;
    }

    /** Rend un nom libre dans son domaine, sans tenir compte de la casse. */
    private function unique(string $domain, string $name, string $separator = '-'): string
    {
        $free = $name;
        for ($i = 2; isset($this->taken[$domain . '|' . mb_strtolower($free)]); $i++) {
            $free = $name . $separator . $i;
        }
        $this->taken[$domain . '|' . mb_strtolower($free)] = true;
        if ($free !== $name) {
            $this->report->warn("$domain « $name » déjà pris, renommé « $free »");
        }
        return $free;
    }

    private function country(?string $code): ?string
    {
        $code = strtoupper(trim((string) $code));
        return preg_match('/^[A-Z]{2}$/', $code) ? $code : null;
    }

    private function loadExisting(): void
    {
        $queries = [
            'jeu' => 'SELECT name FROM games', 'pseudo' => 'SELECT handle FROM players', 'courriel' => 'SELECT email FROM accounts WHERE email IS NOT NULL',
            'équipe' => 'SELECT name FROM teams WHERE archived_at IS NULL', 'adresse de tournoi' => 'SELECT slug FROM tournaments',
        ];
        foreach ($queries as $domain => $sql) {
            foreach ($this->target->pdo->query($sql)->fetchAll(PDO::FETCH_COLUMN) as $name) {
                $this->taken[$domain . '|' . mb_strtolower($name)] = true;
            }
        }
    }

    // ── Catalogue ───────────────────────────────────────────────────────────

    private function games(): void
    {
        $existing = [];
        foreach ($this->target->pdo->query('SELECT id, lower(name) AS name FROM games') as $game) {
            $existing[$game['name']] = $game['id'];
        }
        $all = $this->rows('SELECT 1 FROM {tournois} WHERE jeux = 1 UNION SELECT 1 FROM {maps} WHERE jeux = 1') !== [];
        foreach ($this->rows('SELECT * FROM {jeux} ORDER BY id') as $row) {
            if ((int) $row['id'] === 1 && !$all) {
                continue;
            }
            // Le jeu 1 (« ALL ») signifie « tous les jeux » : repris seulement s'il sert.
            $name = (int) $row['id'] === 1 ? 'Tous jeux' : $this->text($row['nom']);
            $id = $existing[mb_strtolower($name)] ?? null;
            if ($id === null) {
                $id = $this->game($name, $this->text($row['sigle']));
                $existing[mb_strtolower($name)] = $id;
            }
            $this->target->remember('jeux', $row['id'], $id);
            $this->gameByIcon[strtolower($row['icone'])] ??= $id;
        }
        foreach ($this->target->pdo->query('SELECT id, game_id, lower(name) AS name FROM game_maps') as $map) {
            $this->maps[$map['game_id'] . '|' . $map['name']] = $map['id'];
        }
        foreach ($this->rows('SELECT * FROM {maps} ORDER BY id') as $row) {
            $game = $this->target->find('jeux', $row['jeux']);
            if ($game === null) {
                $this->report->warn("carte {$row['nom']} : jeu {$row['jeux']} absent, ignorée");
                continue;
            }
            $this->map($game, $row['nom']);
        }
    }

    private function game(string $name, string $abbreviation = ''): string
    {
        $id = Target::uuid();
        $this->target->insert('games', ['id' => $id, 'name' => $this->unique('jeu', $name, ' '), 'abbreviation' => $abbreviation]);
        $this->report->count('jeux');
        return $id;
    }

    private function map(string $game, ?string $name): ?string
    {
        $name = $this->text($name);
        if ($name === '') {
            return null;
        }
        $key = $game . '|' . mb_strtolower($name);
        if (!isset($this->maps[$key])) {
            $this->maps[$key] = Target::uuid();
            $this->target->insert('game_maps', ['id' => $this->maps[$key], 'game_id' => $game, 'name' => $name]);
            $this->report->count('cartes');
        }
        return $this->maps[$key];
    }

    // ── Joueurs et équipes ──────────────────────────────────────────────────

    private function players(): void
    {
        // Les identifiants négatifs ou nuls sont des comptes techniques du legacy.
        // Courriel en double : il revient au compte connecté le plus récemment.
        $emails = [];
        foreach ($this->rows('SELECT id, email FROM {joueurs} WHERE id > 0 ORDER BY datelogin DESC, id') as $row) {
            $emails[mb_strtolower($this->email($row['email']) ?? '')] ??= (int) $row['id'];
        }
        foreach ($this->rows('SELECT * FROM {joueurs} WHERE id > 0 ORDER BY id') as $row) {
            $legacyId = (int) $row['id'];
            $handle = $this->text($row['pseudo']);
            if ($handle === '') {
                $handle = "joueur-$legacyId";
                $this->report->warn("joueur $legacyId sans pseudo, nommé « $handle »");
            }
            $email = $this->email($row['email']);
            if ($email === null && trim((string) $row['email']) !== '') {
                $this->report->warn("joueur $legacyId : courriel invalide, retiré");
            } elseif ($email !== null && ($emails[mb_strtolower($email)] !== $legacyId || isset($this->taken['courriel|' . mb_strtolower($email)]))) {
                $this->report->warn("joueur $legacyId : courriel déjà utilisé par un autre compte, retiré");
                $email = null;
            }
            [$hash, $algo] = $this->password((string) $row['passwd'], $legacyId);
            $grades = strtolower((string) $row['grade']);
            $has = fn(string $letters): bool => strpbrk($grades, $letters) !== false;
            $banned = !$has('z');
            $created = $this->date($row['dateinscription']) ?? $this->now;
            $account = $this->target->remember('joueurs.compte', $legacyId, Target::uuid());
            $this->target->insert('accounts', [
                'id' => $account, 'email' => $email, 'password_hash' => $hash, 'password_algo' => $algo,
                'locale' => ['francais' => 'fr', 'english' => 'en', 'anglais' => 'en', 'italiano' => 'it', 'italien' => 'it'][$row['langue'] ?? ''] ?? 'fr',
                'global_role' => match (true) {
                    $banned => null, $has('ab') => 'admin', $has('tu') => 'tournament_admin', $has('ej') => 'community_manager', default => null,
                },
                'status' => $banned ? 'suspended' : 'active',
                'suspension_reason' => $banned ? ($this->text($row['sanction']) ?: 'Banni dans phpTournois') : null,
                'created_at' => $created, 'last_login_at' => $this->date($row['datelogin']),
            ]);
            $steam = $this->text($row['steam']);
            $player = $this->target->remember('joueurs', $legacyId, Target::uuid());
            $this->target->insert('players', [
                'id' => $player, 'account_id' => $account, 'handle' => $this->unique('pseudo', $handle), 'country' => $this->country($row['origine']),
                'game_accounts' => (object) ($steam === '' ? [] : ['steam' => $steam]) |> json_encode(...), 'created_at' => $created,
            ]);
            $this->report->count('joueurs et comptes');
        }
    }

    private function email(?string $email): ?string
    {
        $email = trim((string) $email);
        return filter_var($email, FILTER_VALIDATE_EMAIL) ? $email : null;
    }

    /** @return array{?string, ?string} */
    private function password(string $hash, int $legacyId): array
    {
        $algo = match (true) {
            (bool) preg_match('/^[0-9a-f]{32}$/i', $hash) => 'legacy_md5',
            str_starts_with($hash, '$argon2id$') => 'argon2id',
            (bool) preg_match('/^\$2[aby]\$/', $hash) => 'bcrypt',
            default => null,
        };
        if ($algo === null) {
            $this->report->warn("joueur $legacyId : " . ($hash === '' ? 'aucun mot de passe' : 'empreinte non reconnue') . ', réinitialisation nécessaire');
            return [null, null];
        }
        return [$algo === 'legacy_md5' ? strtolower($hash) : $hash, $algo];
    }

    private function teams(): void
    {
        $members = [];
        foreach ($this->rows('SELECT * FROM {appartient} ORDER BY equipe, status, joueur, jeux') as $row) {
            if ($this->target->find('joueurs', $row['joueur']) === null) {
                $this->report->warn("équipe {$row['equipe']} : membre {$row['joueur']} inexistant, ignoré");
                continue;
            }
            $members[$row['equipe']][] = $row;
        }
        foreach ($this->rows('SELECT * FROM {equipes} ORDER BY id') as $row) {
            $legacyId = $row['id'];
            $mine = $members[$legacyId] ?? [];
            $owner = $this->target->find('joueurs', $row['manager']);
            if ($owner === null && $mine) {
                $owner = $this->target->find('joueurs', $mine[0]['joueur']);
                $this->report->warn("équipe $legacyId : manager absent, propriété donnée au joueur {$mine[0]['joueur']}");
            } elseif ($owner === null) {
                $this->report->warn("équipe $legacyId sans manager ni membre, archivée");
            }
            $name = $this->text($row['nom']) ?: ($this->text($row['tag']) ?: "Équipe $legacyId");
            $id = $this->target->remember('equipes', $legacyId, Target::uuid());
            $this->target->insert('teams', [
                'id' => $id, 'name' => $owner === null ? $name : $this->unique('équipe', $name, ' '),
                'tag' => $this->text($row['tag']) ?: mb_substr($name, 0, 20), 'country' => $this->country($row['origine']),
                'owner_player_id' => $owner, 'archived_at' => $owner === null ? $this->now : null,
                'created_at' => $this->date($row['dateinscription']) ?? $this->now,
            ]);
            $this->report->count('équipes');
            $seen = [];
            foreach ($mine as $member) {
                $player = (string) $this->target->find('joueurs', $member['joueur']);
                $game = (int) $member['jeux'] <= 1 ? null : $this->target->find('jeux', $member['jeux']);
                if (isset($seen["$player|$game"])) {
                    continue;    // même joueur, même jeu : la ligne au rôle le plus élevé a été gardée
                }
                $seen["$player|$game"] = true;
                $active = (int) $member['status'] !== 5;
                $this->target->insert('team_members', [
                    'id' => Target::uuid(), 'team_id' => $id, 'player_id' => $player, 'game_id' => $game,
                    'role' => (int) $member['status'] <= 2 ? 'captain' : 'member', 'active' => $active,
                ]);
                if ($active && !in_array($player, $this->teamPlayers[$legacyId] ?? [], true)) {
                    $this->teamPlayers[$legacyId][] = $player;
                }
                $this->report->count("membres d'équipe");
            }
        }
    }

    // ── Tournois ────────────────────────────────────────────────────────────

    private const array STATES = ['C' => 'draft', 'I' => 'registration_open', 'G' => 'registration_closed', 'P' => 'in_progress',
        'H' => 'in_progress', 'F' => 'in_progress', 'T' => 'completed'];

    /**
     * @param array<string, mixed> $row
     * @param array<string, int> $points
     */
    private function tournament(array $row, array $points): void
    {
        $legacyId = (int) $row['id'];
        $status = $row['status'] ?: 'C';
        $state = $status === 'H' && $row['type'] === 'E' ? 'registration_closed' : self::STATES[$status];
        $started = in_array($state, ['in_progress', 'completed'], true);
        $game = $this->target->find('jeux', $row['jeux']) ?? $this->target->find('jeux', 1) ?? $this->target->remember('jeux', 1, $this->game('Tous jeux'));
        $solo = $row['modeequipe'] === 'J';
        $bestOf = max(1, (int) $row['manchesmax']);
        $decision = ['R' => 'games', 'F' => 'aggregate', 'RF' => 'games_then_aggregate'][$row['modematchscore']] ?? 'aggregate';
        if ($bestOf % 2 === 0 && $decision === 'games' && $row['type'] !== 'C') {
            $this->report->warn("tournoi $legacyId : $bestOf manches, nombre pair interdit en arbre, porté à " . ($bestOf + 1) . ' pour les finales');
        }
        $capacity = (int) $row['places'] > 0 ? max(2, (int) $row['places']) : null;
        $name = $this->text($row['nom']) ?: "Tournoi $legacyId";
        $id = $this->target->remember('tournois', $legacyId, Target::uuid());
        $dates = $this->rows('SELECT MIN(NULLIF(date, 0)) AS first, MAX(up) AS last FROM {matchs} WHERE tournois = ?', $legacyId)[0];
        $this->target->insert('tournaments', [
            'id' => $id, 'slug' => $this->unique('adresse de tournoi', Text::slug($name)), 'name' => $name, 'game_id' => $game,
            'participation' => $solo ? 'solo' : 'team',
            // phpTournois ne connaît pas le nombre de joueurs par camp.
            'ruleset' => ['structure' => 'duel', 'roster_size' => 1, 'substitutes' => 0, 'best_of' => $bestOf, 'decision' => $decision,
                'result_unit' => 'score', 'confirmation' => $row['modescore'] === 'J' ? 'opponent' : 'referee'],
            'capacity' => $capacity,
            'registration_mode' => $row['modeinscription'] === 'J' ? 'open' : 'invite', 'state' => $state,
            'starts_at' => $this->date($dates['first']), 'started_at' => $started ? $this->date($dates['first']) ?? $this->now : null,
            'completed_at' => $state === 'completed' ? $this->date($dates['last']) ?? $this->now : null,
        ]);
        $this->report->count('tournois');
        foreach ($this->rows('SELECT joueur FROM {administre} WHERE tournois = ?', $legacyId) as $staff) {
            if ($account = $this->target->find('joueurs.compte', $staff['joueur'])) {
                $this->target->insert('tournament_staff', ['tournament_id' => $id, 'account_id' => $account, 'role' => 'organizer']);
                $this->report->count('organisateurs');
            }
        }

        $matches = $this->rows('SELECT * FROM {matchs} WHERE tournois = ? ORDER BY id', $legacyId);
        $entries = $this->entries($legacyId, $id, $solo, $state, $matches);
        $context = ['label' => "tournoi $legacyId", 'tournament' => $id, 'game' => $game, 'decision' => $decision, 'entries' => $entries,
            'games' => $this->manches($legacyId), 'completed' => $state === 'completed'];
        foreach (array_count_values(array_column($matches, 'type')) as $type => $n) {
            if (!in_array($type, ['P', 'W', 'L'], true)) {
                $this->report->warn("tournoi $legacyId : $n match(s) de type « $type », sans usage connu, ignoré(s)");
            }
        }
        $position = 1;
        if ($row['type'] !== 'E') {
            $groups = max(1, (int) $row['poules']);
            $places = 2 * (int) $row['winner'];
            $next = $row['type'] === 'T' ? ['per_group' => max(1, intdiv($places, $groups)), 'best_next' => $places >= $groups ? $places % $groups : 0,
                'avoid_same_group' => true] : null;
            $this->pools($context, $position++, $groups, $bestOf, $points, $next, ['P' => 'running', 'H' => 'completed', 'F' => 'completed', 'T' => 'completed'][$status] ?? 'pending',
                array_values(array_filter($matches, fn(array $m): bool => $m['type'] === 'P')));
        }
        if ($row['type'] !== 'C') {
            $this->bracket($context, $position, $row, $decision === 'games' ? $bestOf | 1 : $bestOf, ['F' => 'running', 'T' => 'completed'][$status] ?? 'pending',
                array_values(array_filter($matches, fn(array $m): bool => in_array($m['type'], ['W', 'L'], true))));
        }
    }

    /**
     * @param list<array<string, mixed>> $matches
     * @return array<int, array{id: string, seed: int, pool: int, gone: bool}> par identifiant legacy, dans l'ordre des seeds
     */
    private function entries(int $legacyId, string $tournament, bool $solo, string $state, array $matches): array
    {
        $rows = $this->rows('SELECT * FROM {participe} WHERE tournois = ? ORDER BY seed IS NULL, seed, date, equipe', $legacyId);
        $known = array_flip(array_column($rows, 'equipe'));
        foreach ($matches as $m) {
            foreach ([(int) $m['equipe1'], (int) $m['equipe2']] as $id) {
                if ($id > 0 && !isset($known[$id])) {
                    $known[$id] = true;
                    $rows[] = ['equipe' => $id, 'poule' => $m['poule'], 'status' => 'P', 'date' => 0];
                    $this->report->warn("tournoi $legacyId : participant $id présent dans un match mais pas inscrit, ajouté");
                }
            }
        }
        $names = $this->target->pdo->prepare($solo ? 'SELECT handle FROM players WHERE id = ?' : 'SELECT name FROM teams WHERE id = ?');
        $entries = $rosters = [];
        foreach ($rows as $row) {
            $legacyEntry = (int) $row['equipe'];
            $who = $this->target->find($solo ? 'joueurs' : 'equipes', $legacyEntry);
            if ($who === null) {
                $this->report->warn("tournoi $legacyId : participant $legacyEntry inexistant, ignoré");
                continue;
            }
            $names->execute([$who]);
            $entry = ['id' => $this->target->remember("participe.$legacyId", $legacyEntry, Target::uuid()), 'seed' => count($entries) + 1,
                'pool' => (int) $row['poule'], 'gone' => in_array($row['status'], ['F', 'D'], true)];
            $created = $this->date($row['date']) ?? $this->now;
            $this->target->insert('entries', [
                'id' => $entry['id'], 'tournament_id' => $tournament, 'kind' => $solo ? 'solo' : 'team',
                'player_id' => $solo ? $who : null, 'team_id' => $solo ? null : $who, 'display_name' => $names->fetchColumn(),
                'state' => match (true) {
                    $row['status'] === 'D' => 'disqualified', $row['status'] === 'F' => 'withdrawn',
                    $state === 'in_progress' => 'active', $state === 'completed' => 'finished', default => 'accepted',
                },
                'seed' => $entry['seed'], 'created_at' => $created,
            ]);
            $entries[$legacyEntry] = $entry;
            $this->report->count('participants');
            // Le legacy ne fige pas les rosters : on prend les membres actifs actuels.
            foreach ($solo ? [$who] : $this->teamPlayers[$legacyEntry] ?? [] as $player) {
                if (isset($rosters[$player])) {
                    $this->report->warn("tournoi $legacyId : un joueur est dans deux équipes, gardé dans la première seulement");
                    continue;
                }
                $rosters[$player] = true;
                $this->target->insert('entry_members', ['entry_id' => $entry['id'], 'tournament_id' => $tournament, 'player_id' => $player]);
            }
        }
        return $entries;
    }

    /** @return array<int, list<array<string, mixed>>> manches par match */
    private function manches(int $tournament): array
    {
        $games = [];
        foreach ($this->rows('SELECT n.* FROM {manches} n JOIN {matchs} m ON m.id = n.matchi WHERE m.tournois = ? ORDER BY n.id', $tournament) as $row) {
            $games[(int) $row['matchi']][] = $row;
        }
        return $games;
    }

    /**
     * @param array<string, mixed> $context
     * @param array<string, mixed>|null $config
     * @param array<string, mixed>|null $qualification
     */
    private function stage(array $context, int $position, string $name, string $type, ?array $config, ?array $qualification, string $state): string
    {
        $id = Target::uuid();
        $this->target->insert('stages', ['id' => $id, 'tournament_id' => $context['tournament'], 'position' => $position, 'name' => $name,
            'type' => $type, 'config' => $config ?: '{}', 'qualification' => $qualification, 'state' => $state]);
        $this->report->count('étapes');
        return $id;
    }

    private function group(string $stage, string $kind, int $number = 1): string
    {
        $id = Target::uuid();
        $this->target->insert('stage_groups', ['id' => $id, 'stage_id' => $stage, 'kind' => $kind, 'number' => $number]);
        return $id;
    }

    // ── Poules ──────────────────────────────────────────────────────────────

    /**
     * @param array<string, mixed> $context
     * @param array<string, int> $points
     * @param array<string, mixed>|null $next
     * @param list<array<string, mixed>> $matches
     */
    private function pools(array $context, int $position, int $count, int $bestOf, array $points, ?array $next, string $state, array $matches): void
    {
        $scale = ['win' => $points['poulewin'], 'draw' => $points['poulenull'], 'loss' => $points['pouleloose'], 'forfeit' => $points['poulefor']];
        $stage = $this->stage($context, $position, 'Poules', 'round_robin', ['groups' => $count, 'legs' => 1, 'best_of' => $bestOf, 'points' => $scale,
            'tie_breakers' => ['points', 'score_diff'], 'on_withdrawal' => 'forfeit_remaining'], $next, $state);
        if ($state === 'pending') {
            $matches && $this->report->warn("{$context['label']} : poules pas encore lancées, " . count($matches) . ' match(s) à régénérer');
            return;
        }
        $groups = $rows = $rounds = [];
        foreach ($context['entries'] as $legacyId => $entry) {
            $pool = $entry['pool'];
            if ($pool > 0) {
                $groups[$pool] ??= $this->group($stage, 'pool', $pool);
                $rows[$pool][$legacyId] = ['played' => 0, 'wins' => 0, 'draws' => 0, 'losses' => 0, 'points' => 0, 'game_diff' => 0, 'score_diff' => 0, 'old' => 0, 'old_diff' => 0];
            }
            $this->target->insert('stage_entries', ['stage_id' => $stage, 'entry_id' => $entry['id'], 'tournament_id' => $context['tournament'],
                'seed' => $entry['seed'], 'group_id' => $groups[$pool] ?? null, 'status' => $entry['gone'] ? 'withdrawn' : 'active']);
        }
        foreach ($matches as $m) {
            $pair = [(int) $m['equipe1'], (int) $m['equipe2']];
            $pool = (int) $m['poule'];
            if (!isset($rows[$pool][$pair[0]], $rows[$pool][$pair[1]]) || $pair[0] === $pair[1]) {
                $this->report->warn("{$context['label']} : match de poule {$m['id']} incomplet ou hors poule, ignoré");
                continue;
            }
            $round = max(1, (int) $m['tour']);
            $number = $rounds[$pool][$round] = ($rounds[$pool][$round] ?? 0) + 1;
            $played = $this->play($context, $m, array_map(fn(int $e): string => $context['entries'][$e]['id'], $pair), true);
            $this->match($context, $m, $stage, $groups[$pool], "G$pool-R$round-M$number", $round, $number, $played,
                array_map(fn(int $e): array => ['entry', null, $context['entries'][$e]['id']], $pair));
            if ($m['status'] === 'T') {
                $this->oldPoints($rows[$pool], $pair, $m, $context, $scale);
            }
            if ($played['state'] !== 'completed') {
                continue;
            }
            foreach ($pair as $i => $e) {
                $row = &$rows[$pool][$e];
                $row['played']++;
                $row['game_diff'] += $played['wins'][$i] - $played['wins'][1 - $i];
                $row['score_diff'] += $played['totals'][$i] - $played['totals'][1 - $i];
                $result = $played['results'][$i];
                $row[['win' => 'wins', 'draw' => 'draws', 'loss' => 'losses'][$result]]++;
                $row['points'] += $scale[$result === 'loss' && $played['outcome'] !== 'played' ? 'forfeit' : $result];
                unset($row);
            }
        }
        foreach ($rows as $pool => $table) {
            $seed = fn(int $e): int => $context['entries'][$e]['seed'];
            $order = $old = array_keys($table);
            usort($order, fn(int $a, int $b): int => [$table[$b]['points'], $table[$b]['score_diff'], $seed($a)] <=> [$table[$a]['points'], $table[$a]['score_diff'], $seed($b)]);
            usort($old, fn(int $a, int $b): int => [$table[$b]['old'], $table[$b]['old_diff'], $seed($a)] <=> [$table[$a]['old'], $table[$a]['old_diff'], $seed($b)]);
            foreach ($order as $i => $e) {
                $before = array_search($e, $old, true);
                if ($before !== $i) {
                    $this->report->warn(sprintf('%s, poule %d : participant %d classé %d au lieu de %d (calcul legacy fautif sur les forfaits)', $context['label'], $pool, $e, $i + 1, $before + 1));
                }
                $stats = array_diff_key($table[$e], ['old' => 0, 'old_diff' => 0]);
                $this->target->insert('stage_standings', ['stage_id' => $stage, 'group_id' => $groups[$pool], 'entry_id' => $context['entries'][$e]['id'], 'rank' => $i + 1, 'stats' => $stats]);
                if ($next === null && $context['completed'] && count($rows) === 1) {
                    $this->finalRank($context['entries'][$e]['id'], $i + 1);
                }
            }
        }
    }

    /**
     * Points tels que phpTournois les affichait (poules.php:353-430), erreurs comprises, pour signaler les rangs qui changent.
     *
     * @param array<int, array<string, int>> $table
     * @param array{int, int} $pair
     * @param array<string, mixed> $m
     * @param array<string, mixed> $context
     * @param array<string, int> $scale
     */
    private function oldPoints(array &$table, array $pair, array $m, array $context, array $scale): void
    {
        [$wins, $totals] = $this->tally($context['games'][(int) $m['id']] ?? []);
        $score = $context['decision'] === 'aggregate' ? $totals : $wins;
        $loser = $m['statusequipe'] ? (int) $m['statusequipe'][1] - 1 : null;
        foreach ($pair as $i => $e) {
            $table[$e]['old_diff'] += $totals[$i] - $totals[1 - $i];
            $compare = $score[$i] <=> $score[1 - $i];
            if ($compare === 0 && $loser === null && $context['decision'] === 'games_then_aggregate') {
                $compare = $totals[$i] <=> $totals[1 - $i];
            }
            $table[$e]['old'] += match (true) {
                $compare > 0 => $loser === $i ? 0 : $scale['win'],
                $compare < 0 => ($loser === 1 - $i ? $scale['win'] : 0) + $scale['loss'],
                $loser === $i => 0,
                $loser === 1 - $i => $scale['win'],
                default => $scale['draw'],
            };
        }
    }

    private function finalRank(string $entry, int $rank): void
    {
        $this->target->pdo->prepare('UPDATE entries SET final_rank = ? WHERE id = ?')->execute([$rank, $entry]);
    }

    // ── Arbres ──────────────────────────────────────────────────────────────

    /**
     * @param array<string, mixed> $context
     * @param array<string, mixed> $row
     * @param list<array<string, mixed>> $matches
     */
    private function bracket(array $context, int $position, array $row, int $bestOf, string $state, array $matches): void
    {
        $double = $row['elimination'] === 'D';
        $type = $double ? 'double_elimination' : 'single_elimination';
        try {
            $tree = new Bracket((int) $row['winner'], $double, (int) $row['looser']);
        } catch (DomainException $e) {
            $this->report->warn("{$context['label']} : {$e->getMessage()}, " . count($matches) . ' match(s) de finale ignoré(s)');
            $this->stage($context, $position, 'Phase finale', $type, ['best_of' => $bestOf], null, 'pending');
            return;
        }
        $config = ['best_of' => $bestOf] + ($double ? ['grand_final' => 'single', 'losers_from_round' => $tree->losersFrom] : []);
        $stage = $this->stage($context, $position, 'Phase finale', $type, $config, null, $state);
        if ($state === 'pending') {
            $matches && $this->report->warn("{$context['label']} : finales pas encore lancées, " . count($matches) . ' match(s) à régénérer');
            return;
        }

        $nodes = [];
        foreach ($matches as $m) {
            $place = $tree->locate($m['type'], (int) $m['finale'], (int) $m['numero']);
            if ($place === null) {
                $this->report->warn("{$context['label']} : match {$m['id']} ({$m['type']} 1/{$m['finale']} n° {$m['numero']}) hors de l'arbre, ignoré");
                continue;
            }
            $nodes[vsprintf('%s-R%d-M%d', $place)] = ['row' => $m, 'place' => $place];
        }
        // L'arbre principal d'abord, puis le loser bracket, puis la finale : les sources précèdent toujours.
        uasort($nodes, fn(array $a, array $b): int => [strpos('WLF', $a['place'][0]), ...array_slice($a['place'], 1)] <=> [strpos('WLF', $b['place'][0]), ...array_slice($b['place'], 1)]);

        $present = [];
        foreach ($nodes as $node) {
            $present += array_flip([(int) $node['row']['equipe1'], (int) $node['row']['equipe2']]);
        }
        $seeded = array_filter($context['entries'], fn(int $e): bool => isset($present[$e]), ARRAY_FILTER_USE_KEY);
        $seeds = [];
        foreach ($seeded as $entry) {
            $seeds[$entry['id']] = count($seeds) + 1;
            $this->target->insert('stage_entries', ['stage_id' => $stage, 'entry_id' => $entry['id'], 'tournament_id' => $context['tournament'],
                'seed' => $seeds[$entry['id']], 'status' => $entry['gone'] ? 'withdrawn' : 'active']);
        }
        $groups = ['W' => $this->group($stage, 'winners')] + ($double ? ['L' => $this->group($stage, 'losers'), 'F' => $this->group($stage, 'final')] : []);

        $ids = $winner = $loser = $exit = [];
        foreach ($nodes as $key => $node) {
            $m = $node['row'];
            $slots = $occupants = [];
            foreach ($tree->sources(...$node['place']) as $i => $source) {
                $legacyId = (int) $m['equipe' . ($i + 1)];
                $actual = $context['entries'][$legacyId]['id'] ?? null;
                $origin = $source === null ? null : ($ids[$source[1]] ?? null);
                if ($origin === null) {
                    $occupants[] = $actual ?? self::EMPTY;
                    $slots[] = [$actual === null ? 'empty' : 'entry', null, $actual];
                    continue;
                }
                $expected = ($source[0] === 'winner' ? $winner : $loser)[$source[1]];
                if ($actual !== null && $actual !== $expected) {
                    if ($expected !== null) {
                        $this->report->warn("{$context['label']} : $key, place " . ($i + 1) . " tenue par $legacyId et non par l'occupant attendu ; choix de l'organisateur conservé");
                        $slots[] = ['entry', null, $actual];
                    } else {
                        $slots[] = [$source[0], $origin, $actual];
                    }
                    $occupants[] = $actual;
                    continue;
                }
                $occupants[] = $expected;
                $slots[] = [$source[0], $origin, $expected === self::EMPTY ? null : $expected];
            }
            if ($slots[0][2] !== null && $slots[0][2] === $slots[1][2]) {
                $this->report->warn("{$context['label']} : $key oppose un participant à lui-même, seconde place vidée");
                $slots[1] = ['empty', null, null];
                $occupants[1] = self::EMPTY;
            }
            $played = $this->play($context, $m, $occupants, false);
            $ids[$key] = $this->match($context, $m, $stage, $groups[$node['place'][0]], $key, $node['place'][1], $node['place'][2], $played, $slots);
            $index = array_search('win', $played['results'], true);
            $winner[$key] = $loser[$key] = null;
            if ($played['state'] === 'cancelled' && $occupants === [self::EMPTY, self::EMPTY]) {
                $winner[$key] = $loser[$key] = self::EMPTY;
            } elseif ($played['outcome'] === 'bye') {
                $winner[$key] = $occupants[$occupants[0] === self::EMPTY ? 1 : 0];
                $loser[$key] = self::EMPTY;
            } elseif ($index !== false) {
                $winner[$key] = $occupants[$index];
                $loser[$key] = $occupants[1 - $index];
                [$prefix, $round] = $node['place'];
                $level = match (true) {
                    $prefix === 'F' => 1000, $prefix === 'L' => 100 + $round, !$double || $round < $tree->losersFrom => $round, default => null,
                };
                if ($level !== null) {
                    $exit[$loser[$key]] = $level;
                }
            }
        }
        if ($state === 'completed') {
            $this->treeStandings($context, $stage, $groups['W'], $seeds, $exit);
        }
    }

    /**
     * @param array<string, mixed> $context
     * @param array<string, int> $seeds
     * @param array<string, int> $exit tour de sortie de chaque éliminé
     */
    private function treeStandings(array $context, string $stage, string $group, array $seeds, array $exit): void
    {
        $level = fn(string $e): int => $exit[$e] ?? PHP_INT_MAX;
        if (count(array_filter(array_keys($seeds), fn(string $e): bool => !isset($exit[$e]))) !== 1) {
            $this->report->warn("{$context['label']} : arbre terminé sans vainqueur unique, classement final non calculé");
            return;
        }
        uksort($seeds, fn(string $a, string $b): int => [$level($b), $seeds[$a]] <=> [$level($a), $seeds[$b]]);
        $order = array_keys($seeds);
        foreach ($order as $i => $entry) {
            $tier = array_keys(array_filter($order, fn(string $e): bool => $level($e) === $level($entry)));
            $this->target->insert('stage_standings', ['stage_id' => $stage, 'group_id' => $group, 'entry_id' => $entry, 'rank' => $i + 1,
                'placement_from' => min($tier) + 1, 'placement_to' => max($tier) + 1]);
            $this->finalRank($entry, $i + 1);
        }
    }

    // ── Rencontres ──────────────────────────────────────────────────────────

    /**
     * @param list<array<string, mixed>> $games
     * @return array{array{int, int}, array{int, int}} manches gagnées et sommes
     */
    private function tally(array $games): array
    {
        $wins = $totals = [0, 0];
        foreach ($games as $game) {
            $score = [(int) $game['score1'], (int) $game['score2']];
            $totals = [$totals[0] + $score[0], $totals[1] + $score[1]];
            if ($score[0] !== $score[1]) {
                $wins[$score[0] > $score[1] ? 0 : 1]++;
            }
        }
        return [$wins, $totals];
    }

    /**
     * État et résultat d'un match legacy selon ses occupants (id, « empty » ou null si inconnu).
     *
     * @param array<string, mixed> $context
     * @param array<string, mixed> $m
     * @param list<?string> $occupants
     * @return array<string, mixed>
     */
    private function play(array $context, array $m, array $occupants, bool $drawAllowed): array
    {
        $out = ['state' => 'pending', 'outcome' => null, 'results' => [null, null], 'scores' => [null, null], 'wins' => [0, 0], 'totals' => [0, 0], 'forfeited' => null, 'games' => []];
        if (in_array(null, $occupants, true)) {
            $out['state'] = $context['completed'] ? 'cancelled' : 'pending';
            return $out;
        }
        $empty = count(array_keys($occupants, self::EMPTY, true));
        if ($empty > 0) {
            return ['state' => $empty === 2 ? 'cancelled' : 'completed', 'outcome' => $empty === 2 ? null : 'bye'] + $out;
        }
        if ($m['status'] !== 'T') {
            $out['state'] = $context['completed'] ? 'cancelled' : ['C' => 'ready', 'A' => 'ready', 'D' => 'live', 'V' => 'reported', 'F' => 'disputed'][$m['status']] ?? 'ready';
            if ($context['completed']) {
                $this->report->warn("{$context['label']} : match {$m['id']} jamais terminé, annulé");
            }
            return $out;
        }
        $games = $context['games'][(int) $m['id']] ?? [];
        [$wins, $totals] = $this->tally($games);
        if ($m['statusequipe']) {
            $lost = (int) $m['statusequipe'][1] - 1;
            $bestOf = $this->bestOf($context, $m);
            $need = $bestOf % 2 ? intdiv($bestOf, 2) + 1 : $bestOf;
            // Les manches saisies avant le forfait restent consultables, sans compter au classement.
            $kept = array_values(array_filter($games, fn(array $g): bool => (int) $g['score1'] !== 0 || (int) $g['score2'] !== 0));
            $scores = $lost === 0 ? [0, $need] : [$need, 0];
            return ['state' => 'completed', 'outcome' => 'forfeit', 'results' => $lost === 0 ? ['loss', 'win'] : ['win', 'loss'],
                'scores' => $scores, 'wins' => $scores, 'forfeited' => $lost, 'games' => $kept] + $out;
        }
        $compare = match ($context['decision']) {
            'games' => $wins[0] <=> $wins[1], 'aggregate' => $totals[0] <=> $totals[1], default => $wins[0] <=> $wins[1] ?: $totals[0] <=> $totals[1],
        };
        if ($compare === 0 && !$drawAllowed) {
            $this->report->warn("{$context['label']} : match d'arbre {$m['id']} terminé sur un nul, à arbitrer");
            return ['state' => 'disputed', 'games' => $games] + $out;
        }
        return ['state' => 'completed', 'outcome' => 'played', 'results' => [['loss', 'draw', 'win'][$compare + 1], ['win', 'draw', 'loss'][$compare + 1]],
            'scores' => $context['decision'] === 'aggregate' ? $totals : $wins, 'wins' => $wins, 'totals' => $totals, 'games' => $games] + $out;
    }

    /**
     * @param array<string, mixed> $context
     * @param array<string, mixed> $m
     */
    private function bestOf(array $context, array $m): int
    {
        return max(1, count($context['games'][(int) $m['id']] ?? []));
    }

    /**
     * @param array<string, mixed> $context
     * @param array<string, mixed> $m
     * @param array<string, mixed> $played
     * @param list<array{string, ?string, ?string}> $slots [source, rencontre source, participant]
     */
    private function match(array $context, array $m, string $stage, string $group, string $key, int $round, int $position, array $played, array $slots): string
    {
        $id = $this->target->remember('matchs', $m['id'], Target::uuid());
        $this->target->insert('matches', [
            'id' => $id, 'stage_id' => $stage, 'group_id' => $group, 'key' => $key, 'round' => $round, 'position' => $position, 'best_of' => $this->bestOf($context, $m),
            'state' => $played['state'], 'outcome' => $played['outcome'], 'scheduled_at' => $this->date($m['date']),
            'completed_at' => $played['state'] === 'completed' ? $this->date($m['up']) ?? $this->date($m['date']) ?? $this->now : null,
        ]);
        foreach ($slots as $i => [$source, $origin, $entry]) {
            $this->target->insert('match_slots', ['match_id' => $id, 'stage_id' => $stage, 'number' => $i + 1, 'source_type' => $source, 'source_match_id' => $origin,
                'entry_id' => $entry, 'score' => $played['scores'][$i], 'result' => $played['results'][$i], 'forfeited' => $played['forfeited'] === $i]);
        }
        foreach ($played['games'] as $i => $game) {
            $this->target->insert('match_games', ['match_id' => $id, 'number' => $i + 1, 'map_id' => $this->map($context['game'], $game['map'])]);
            foreach ([1, 2] as $slot) {
                $this->target->insert('game_results', ['match_id' => $id, 'game_number' => $i + 1, 'slot' => $slot, 'value' => (int) $game["score$slot"]]);
            }
        }
        if (in_array($played['state'], ['live', 'reported', 'disputed'], true)) {
            $reports = [];
            foreach ($this->rows('SELECT * FROM {manches_report} WHERE matchi = ? ORDER BY id', $m['id']) as $report) {
                $reports[(int) $report['equipe']][] = ['values' => [(int) $report['score1'], (int) $report['score2']]];    // « equipe » est ici le côté, 1 ou 2
            }
            foreach (array_intersect_key($reports, [1 => 1, 2 => 1]) as $slot => $values) {
                $this->target->insert('score_reports', ['id' => Target::uuid(), 'match_id' => $id, 'slot' => $slot, 'games' => $values]);
                $this->report->count('scores déclarés');
            }
        }
        $this->report->count('rencontres');
        return $id;
    }

    // ── Ladders ─────────────────────────────────────────────────────────────

    /** @param array<string, mixed> $row */
    private function ladder(array $row): void
    {
        $legacyId = (int) $row['id'];
        $label = "ladder $legacyId";
        $teams = (string) $row['ladder_type'] === '2';
        $name = $this->text($row['ladder_name']) ?: "Ladder $legacyId";
        // « jeux » contient le nom du fichier d'icône choisi à la création.
        $icon = strtolower((string) $row['jeux']);
        $game = $this->gameByIcon[$icon] ??= $this->game(pathinfo($icon, PATHINFO_FILENAME) ?: 'Tous jeux');
        $closed = (int) $row['close'] === 1;
        $start = max(0, (int) $row['def_pts']);
        $tournament = $this->target->remember('ladder_data', $legacyId, Target::uuid());
        $this->target->insert('tournaments', [
            'id' => $tournament, 'slug' => $this->unique('adresse de tournoi', Text::slug($name)), 'name' => $name, 'description' => $this->text($row['reglement']), 'game_id' => $game,
            'participation' => $teams ? 'team' : 'solo', 'ruleset' => ['structure' => 'duel', 'roster_size' => 1, 'substitutes' => 0, 'best_of' => 1,
                'decision' => 'games', 'result_unit' => 'score', 'confirmation' => 'opponent'],
            'registration_mode' => 'open', 'state' => $closed ? 'completed' : 'in_progress', 'started_at' => $this->now, 'completed_at' => $closed ? $this->now : null,
        ]);
        $this->report->count('ladders');
        $context = ['label' => $label, 'tournament' => $tournament];
        $stage = $this->stage($context, 1, 'Ladder', 'ladder', ['rating_system' => 'elo', 'initial_rating' => $start, 'k_factor' => 32, 'max_diff' => 400,
            'max_open_challenges' => null, 'max_rating_gap' => null, 'challenge_expiry_hours' => null, 'rematch_cooldown_hours' => null, 'inactivity_days' => null],
            null, $closed ? 'completed' : 'running');
        $group = $this->group($stage, 'ladder');

        /** @var array<int, string> $entries par joueur ou équipe legacy */
        $entries = [];
        $rosters = [];
        foreach ($this->rows('SELECT * FROM {lad_part} WHERE ladder_id = ? ORDER BY pts DESC, total_match DESC, joueur_id', $legacyId) as $part) {
            $who = (int) $part[$teams ? 'teamid' : 'joueur_id'];
            $target = $this->target->find($teams ? 'equipes' : 'joueurs', $who);
            if ($target === null || isset($entries[$who])) {
                $this->report->warn("$label : participant $who " . ($target === null ? 'inexistant' : 'inscrit deux fois, meilleure cote gardée'));
                continue;
            }
            $query = $this->target->pdo->prepare($teams ? 'SELECT name FROM teams WHERE id = ?' : 'SELECT handle FROM players WHERE id = ?');
            $query->execute([$target]);
            $entries[$who] = $this->target->remember("lad_part.$legacyId", $who, Target::uuid());
            $this->target->insert('entries', ['id' => $entries[$who], 'tournament_id' => $tournament, 'kind' => $teams ? 'team' : 'solo',
                'player_id' => $teams ? null : $target, 'team_id' => $teams ? $target : null, 'display_name' => $query->fetchColumn(), 'state' => $closed ? 'finished' : 'active']);
            foreach ($teams ? $this->teamPlayers[$who] ?? [] : [$target] as $player) {
                if (!isset($rosters[$player])) {
                    $rosters[$player] = true;
                    $this->target->insert('entry_members', ['entry_id' => $entries[$who], 'tournament_id' => $tournament, 'player_id' => $player]);
                }
            }
            $this->target->insert('stage_entries', ['stage_id' => $stage, 'entry_id' => $entries[$who], 'tournament_id' => $tournament, 'seed' => count($entries)]);
            $this->target->insert('ladder_ratings', ['stage_id' => $stage, 'entry_id' => $entries[$who], 'initial_rating' => (int) $part['pts'], 'rating' => (int) $part['pts']]);
            $this->report->count('participants de ladder');
        }

        $number = 0;
        $open = [];
        foreach ($this->rows('SELECT * FROM {ladder_match} WHERE ladder_id = ? ORDER BY id', $legacyId) as $m) {
            $pair = $teams ? [(int) $m['t1_id'], (int) $m['t2_id']] : [(int) $m['j1'], (int) $m['j2']];
            if (!isset($entries[$pair[0]], $entries[$pair[1]]) || $pair[0] === $pair[1]) {
                $this->report->warn("$label : match {$m['id']} sans participants valides, ignoré");
                continue;
            }
            $slots = [$entries[$pair[0]], $entries[$pair[1]]];
            $when = $this->ladderDate((string) $m['date']) ?? $this->date($m['date_up']) ?? $this->now;
            if (in_array($m['valide'], ['D', 'B'], true) || ($m['valide'] !== 'V' && !$closed)) {
                $match = null;
                if ($closed) {
                    $this->report->warn("$label fermé : défi {$m['id']} en cours, ignoré");
                    continue;
                }
                if ($m['valide'] === 'D') {
                    $couple = min($slots) . max($slots);
                    if (isset($open[$couple])) {
                        $this->report->warn("$label : défi {$m['id']} en double pour la même paire, ignoré");
                        continue;
                    }
                    $open[$couple] = true;
                } else {
                    $match = $this->ladderMatch($stage, $group, ++$number, $m, $slots, $when, $m['valide'] === 'B' ? 'ready' : 'live');
                    if ($m['valide'] !== 'B') {
                        $this->report->warn("$label : match {$m['id']}, score déclaré d'un seul côté, à ressaisir");
                    }
                }
                $this->target->insert('challenges', ['id' => Target::uuid(), 'stage_id' => $stage, 'challenger_entry_id' => $slots[0], 'challenged_entry_id' => $slots[1],
                    'awaiting_entry_id' => $slots[1], 'state' => $match === null ? 'proposed' : 'accepted', 'proposed_for' => $when, 'match_id' => $match]);
                $this->report->count('défis');
                continue;
            }
            if ($m['valide'] !== 'V') {
                $this->report->warn("$label : match {$m['id']} non validé, ignoré");
                continue;
            }
            $this->ladderMatch($stage, $group, ++$number, $m, $slots, $when, 'completed');
        }
    }

    /**
     * @param array<string, mixed> $m
     * @param array{string, string} $slots
     */
    private function ladderMatch(string $stage, string $group, int $number, array $m, array $slots, string $when, string $state): string
    {
        $id = $this->target->remember('ladder_match', $m['id'], Target::uuid());
        $done = $state === 'completed';
        // Historique : consultable, mais exclu du calcul de la cote.
        $this->target->insert('matches', ['id' => $id, 'stage_id' => $stage, 'group_id' => $group, 'key' => "D-M$number", 'round' => 1, 'position' => $number,
            'state' => $state, 'outcome' => $done ? 'played' : null, 'rated' => !$done, 'scheduled_at' => $when, 'completed_at' => $done ? $this->date($m['date_up']) ?? $when : null]);
        $score = [(int) $m['s1'], (int) $m['s2']];
        if ($done) {
            $this->target->insert('match_games', ['match_id' => $id, 'number' => 1]);
        }
        foreach ($slots as $i => $entry) {
            $result = ['loss', 'draw', 'win'][($score[$i] <=> $score[1 - $i]) + 1];
            $this->target->insert('match_slots', ['match_id' => $id, 'stage_id' => $stage, 'number' => $i + 1, 'source_type' => 'entry', 'entry_id' => $entry,
                'score' => $done ? (int) ($result === 'win') : null, 'result' => $done ? $result : null]);
            if ($done) {
                $this->target->insert('game_results', ['match_id' => $id, 'game_number' => 1, 'slot' => $i + 1, 'value' => $score[$i]]);
            }
        }
        $this->report->count('rencontres de ladder');
        return $id;
    }

    /** « 31/12/2005-21:30 », avec ou sans zéros. Le legacy n'enregistre pas de fuseau : lu en UTC. */
    private function ladderDate(string $date): ?string
    {
        if (!preg_match('#^(\d{1,2})/(\d{1,2})/(\d{2,4})-(\d{1,2}):(\d{1,2})$#', trim($date), $p) || !checkdate((int) $p[2], (int) $p[1], (int) $p[3] % 100 + 2000)) {
            return null;
        }
        return sprintf('%04d-%02d-%02dT%02d:%02d:00Z', (int) $p[3] % 100 + 2000, $p[2], $p[1], min(23, (int) $p[4]), min(59, (int) $p[5]));
    }
}
