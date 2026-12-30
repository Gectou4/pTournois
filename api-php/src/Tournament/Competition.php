<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Auth\Identity;
use App\Db\Db;
use App\Engine\EngineException;
use App\Engine\ErrorCode;
use App\Engine\QualificationRule;
use App\Engine\Result;
use App\Engine\StageFactory;
use App\Engine\StageType;
use App\Fields;
use App\Http\Problem;
use App\Json;

/**
 * Déroulement d'un tournoi : étapes, rencontres, retraits (domain.md, § 5 et 6).
 * Chaque méthode suppose le tournoi verrouillé par l'appelant.
 */
final readonly class Competition
{
    private const int MAXIMUM = 2147483647;

    /** Le participant `e` devait jouer l'étape `s` : c'est la première, ou il était qualifié par la précédente. */
    private const string HAD_PLACE = "(s.position = 1 OR EXISTS (
        SELECT 1 FROM stage_entries q JOIN stages p ON p.id = q.stage_id
        WHERE p.tournament_id = s.tournament_id AND p.position = s.position - 1 AND q.entry_id = e.id AND q.status = 'advanced'))";

    public function __construct(
        private Db $db,
        private Matches $matches,
        private StageStore $stages,
        private LadderStore $ladders,
        private Standings $standings,
    ) {
    }

    // ── Étapes ──────────────────────────────────────────────────────────────

    public static function isLadder(Fields $stage): bool
    {
        return StageType::Ladder === StageType::from($stage->string('type'));
    }

    private function stage(string $id): Fields
    {
        return $this->db->one('SELECT * FROM stages WHERE id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    private function neighbour(Fields $stage, int $offset): ?Fields
    {
        return $this->db->one('SELECT * FROM stages WHERE tournament_id = :id AND position = :position', [
            'id' => $stage->string('tournament_id'), 'position' => $stage->int('position') + $offset,
        ]);
    }

    private function setState(Fields $stage, string $state): void
    {
        $this->db->update('stages', ['state' => $state], ['id' => $stage->string('id')]);
    }

    /**
     * Un participant retiré avant la génération reste en fin de liste : sa disqualification peut encore être annulée.
     *
     * @param list<string> $entries participants, par seed
     */
    public function setSeeds(Fields $stage, array $entries): void
    {
        $id = $stage->string('id');
        $gone = array_map(static fn (Fields $row): string => $row->string('entry_id'), $this->db->all(
            "SELECT entry_id FROM stage_entries WHERE stage_id = :id AND status = 'withdrawn' ORDER BY seed",
            ['id' => $id],
        ));
        $all = [...$entries, ...array_values(array_diff($gone, $entries))];
        $this->db->run('DELETE FROM stage_entries WHERE stage_id = :id', ['id' => $id]);
        $rows = [];
        foreach ($all as $i => $entry) {
            $rows[] = ['stage_id' => $id, 'entry_id' => $entry, 'tournament_id' => $stage->string('tournament_id'), 'seed' => $i + 1, 'status' => $i < \count($entries) ? 'active' : 'withdrawn'];
        }
        $this->db->insertAll('stage_entries', $rows);
    }

    /** @return list<string> participants encore en jeu, par seed */
    public function seeds(string $stage): array
    {
        return array_map(
            static fn (Fields $row): string => $row->string('entry_id'),
            $this->db->all("SELECT entry_id FROM stage_entries WHERE stage_id = :id AND status <> 'withdrawn' ORDER BY seed", ['id' => $stage]),
        );
    }

    /** Crée les rencontres d'une étape `pending` dont les participants sont connus. */
    public function generate(Fields $stage, Fields $tournament): void
    {
        if ('completed' !== ($this->neighbour($stage, -1)?->string('state') ?? 'completed')) {
            throw Problem::conflict('stage-not-complete', 'L\'étape précédente n\'est pas terminée.');
        }
        $entries = $this->seeds($stage->string('id'));
        $this->db->run('DELETE FROM stage_entries WHERE stage_id = :id', ['id' => $stage->string('id')]);
        $this->setSeeds($stage, $entries);
        if (self::isLadder($stage)) {
            $this->ladders->open($stage);
        } else {
            $board = $this->stages->load($stage, $tournament->json('ruleset'));
            $this->checkTiers($stage, $tournament->json('ruleset'), array_keys($board->status));
            $board->engine->generate();
            $this->stages->save($board);
        }
        $this->setState($stage, 'ready');
    }

    /**
     * Refuse d'emblée un arbre dont la règle de qualification couperait un palier : l'étape ne pourrait pas se clore.
     *
     * @param list<string> $entries
     */
    private function checkTiers(Fields $stage, Fields $ruleset, array $entries): void
    {
        $type = StageType::from($stage->string('type'));
        if (null === $stage->optionalString('qualification') || !\in_array($type, [StageType::SingleElimination, StageType::DoubleElimination], true)) {
            return;
        }
        $trial = StageFactory::create($type, $stage->json('config')->values, $entries, Rules::engine($ruleset));
        $trial->generate();
        foreach ($trial->encounters() as $encounter) {
            if (!$encounter->state->isOver()) {
                $trial->record($encounter->key, Result::forfeit([2]));
            }
        }
        $trial->qualifiers(QualificationRule::fromArray($stage->json('qualification')->values));
    }

    /** Une rencontre corrigée garde sa trace, même remise à jouer : elle ne s'efface plus. */
    private function hasStarted(Fields $match): bool
    {
        return Matches::hasStarted($match) || null !== $this->db->one('SELECT 1 FROM match_corrections WHERE match_id = :id LIMIT 1', ['id' => $match->string('id')]);
    }

    /** Annule la génération, si aucune rencontre n'a commencé. */
    public function cancelGeneration(Fields $stage): void
    {
        $id = $stage->string('id');
        if (array_any($this->matches->ofStage($id), $this->hasStarted(...))) {
            throw Problem::conflict('invalid-transition', 'Une rencontre a déjà commencé.');
        }
        $this->db->run('DELETE FROM challenges WHERE stage_id = :id', ['id' => $id]);
        $this->db->run('DELETE FROM ladder_ratings WHERE stage_id = :id', ['id' => $id]);
        $this->stages->clear($id);
        $this->recallExcluded($id);
        // Un participant retiré entre-temps ne revient pas dans la nouvelle génération.
        $this->setSeeds($stage, array_values(array_diff($this->seeds($id), $this->withdrawnEntries($stage))));
        $this->setState($stage, 'pending');
    }

    /** Remet dans la liste, comme retirés, les disqualifiés d'avant la génération : ils peuvent de nouveau être réintégrés. */
    private function recallExcluded(string $stage): void
    {
        $this->db->run(
            "INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed, status)
             SELECT s.id, e.id, e.tournament_id,
                    (SELECT COALESCE(max(seed), 0) FROM stage_entries WHERE stage_id = s.id) + row_number() OVER (ORDER BY e.seed NULLS LAST, e.created_at, e.id),
                    'withdrawn'
             FROM stages s JOIN entries e ON e.tournament_id = s.tournament_id AND e.state = 'disqualified'
             WHERE s.id = :id AND NOT EXISTS (SELECT 1 FROM stage_entries x WHERE x.stage_id = s.id AND x.entry_id = e.id) AND ".self::HAD_PLACE,
            ['id' => $stage],
        );
    }

    /** @return list<string> */
    private function withdrawnEntries(Fields $stage): array
    {
        return array_map(static fn (Fields $row): string => $row->string('id'), $this->db->all(
            "SELECT id FROM entries WHERE tournament_id = :id AND state IN ('withdrawn', 'disqualified')",
            ['id' => $stage->string('tournament_id')],
        ));
    }

    /** Clôt l'étape, fige son classement et transmet ses qualifiés. */
    public function close(Fields $stage, Fields $tournament): void
    {
        $id = $stage->string('id');
        $ruleset = $tournament->json('ruleset');
        $next = $this->neighbour($stage, 1);
        $rule = null === $next ? null : QualificationRule::fromArray($stage->json('qualification')->values);
        if (self::isLadder($stage)) {
            if (null !== $this->db->one("SELECT 1 FROM matches WHERE stage_id = :id AND state IN ('live', 'reported', 'disputed') LIMIT 1", ['id' => $id])) {
                throw Problem::conflict('stage-not-complete', 'Des rencontres sont en cours.');
            }
            $this->cancelChallenges($id);
            $qualified = null === $rule ? [] : $this->ladders->qualifiers($stage, $ruleset, $rule);
        } else {
            $engine = $this->stages->load($stage, $ruleset)->engine;
            EngineException::unless($engine->isComplete(), ErrorCode::StageNotComplete);
            $qualified = null === $rule ? [] : $engine->qualifiers($rule);
        }
        $this->standings->store($stage, $ruleset);
        $this->setState($stage, 'completed');
        if (null === $next) {
            return;
        }
        $this->setSeeds($next, array_values(array_diff($qualified, $this->withdrawnEntries($stage))));
        $this->db->run(
            "UPDATE stage_entries s SET status = CASE WHEN EXISTS (SELECT 1 FROM stage_entries n WHERE n.stage_id = :next AND n.entry_id = s.entry_id)
                THEN 'advanced' ELSE 'eliminated' END
             WHERE s.stage_id = :id AND s.status <> 'withdrawn'",
            ['id' => $id, 'next' => $next->string('id')],
        );
        $this->db->run(
            "UPDATE entries e SET state = 'eliminated', updated_at = now() FROM stage_entries s
             WHERE s.stage_id = :id AND s.entry_id = e.id AND s.status = 'eliminated' AND e.state = 'active'",
            ['id' => $id],
        );
    }

    /** Rouvre une étape close, si la suivante n'a pas commencé. */
    public function reopen(Fields $stage, Fields $tournament): void
    {
        $id = $stage->string('id');
        $next = $this->neighbour($stage, 1);
        if (null !== $next) {
            if (!\in_array($next->string('state'), ['pending', 'ready'], true)) {
                throw Problem::conflict('downstream-started');
            }
            if ('ready' === $next->string('state')) {
                $this->cancelGeneration($next);
            }
            $this->db->run('DELETE FROM stage_entries WHERE stage_id = :id', ['id' => $next->string('id')]);
            $this->db->run(
                "UPDATE entries e SET state = 'active', updated_at = now() FROM stage_entries s
                 WHERE s.stage_id = :id AND s.entry_id = e.id AND s.status = 'eliminated' AND e.state = 'eliminated'",
                ['id' => $id],
            );
            $this->db->run("UPDATE stage_entries SET status = 'active' WHERE stage_id = :id AND status <> 'withdrawn'", ['id' => $id]);
        }
        // Retiré depuis la clôture : ses rencontres jouées restent acquises, mais il ne se qualifie plus.
        $this->db->run(
            "UPDATE stage_entries s SET status = 'withdrawn' FROM entries e WHERE s.stage_id = :id AND e.id = s.entry_id AND e.state IN ('withdrawn', 'disqualified')",
            ['id' => $id],
        );
        $this->standings->drop($id);
        $this->setState($stage, 'running');
        if (self::isLadder($stage)) {
            $this->forfeitWithdrawn($stage, $tournament);
            $this->ladders->replay($stage, $tournament->json('ruleset'));
        } else {
            $this->stages->save($this->stages->load($stage, $tournament->json('ruleset')));
        }
    }

    /** @return int numéro du tour créé */
    public function nextRound(Fields $stage, Fields $tournament): int
    {
        self::requireRounds($stage);
        $board = $this->stages->load($stage, $tournament->json('ruleset'));
        $created = $board->engine->generate();
        $this->stages->save($board);
        $this->db->update('stages', [], ['id' => $stage->string('id')]);

        return $created[0]->round ?? throw new \LogicException('Tour sans rencontre.');
    }

    public function cancelRound(Fields $stage, Fields $tournament, int $round): void
    {
        self::requireRounds($stage);
        $matches = $this->matches->ofStage($stage->string('id'));
        $last = max([0, ...array_map(static fn (Fields $row): int => $row->int('round'), $matches)]);
        if ($round > $last) {
            throw Problem::notFound();
        }
        if ($round < $last) {
            throw Problem::conflict('invalid-transition', 'Seul le dernier tour s\'annule.');
        }
        if (1 === $round) {
            throw Problem::conflict('invalid-transition', 'Le premier tour s\'annule avec la génération de l\'étape.');
        }
        if (array_any($matches, fn (Fields $row): bool => $row->int('round') === $round && $this->hasStarted($row))) {
            throw Problem::conflict('invalid-transition', 'Une rencontre de ce tour a commencé.');
        }
        $this->stages->dropRound($stage->string('id'), $round);
        // Recalcule les statuts, qui dépendent du dernier tour.
        $this->stages->save($this->stages->load($stage, $tournament->json('ruleset')));
        $this->db->update('stages', [], ['id' => $stage->string('id')]);
    }

    private static function requireRounds(Fields $stage): void
    {
        if (!\in_array(StageType::from($stage->string('type')), [StageType::Swiss, StageType::FfaPoints], true)) {
            throw Problem::conflict('invalid-transition', 'Seuls un suisse et une étape FFA avancent par tours.');
        }
        self::requireOpen($stage);
    }

    public static function requireOpen(Fields $stage): void
    {
        match ($stage->string('state')) {
            'pending' => throw Problem::conflict('invalid-transition', 'L\'étape n\'est pas générée.'),
            'completed' => throw Problem::conflict('stage-complete'),
            default => null,
        };
    }

    // ── Rencontres ──────────────────────────────────────────────────────────

    public function start(Fields $match): void
    {
        Matches::requireOpenStage($match);
        match ($match->string('state')) {
            'ready' => null,
            'pending' => throw Problem::conflict('match-not-ready'),
            default => throw Problem::conflict('invalid-transition'),
        };
        $this->db->run("UPDATE matches SET state = 'live', started_at = now(), version = version + 1, updated_at = now() WHERE id = :id", ['id' => $match->string('id')]);
        $this->markRunning($match->string('stage_id'));
    }

    private function markRunning(string $stage): void
    {
        $this->db->run("UPDATE stages SET state = 'running', version = version + 1, updated_at = now() WHERE id = :id AND state = 'ready'", ['id' => $stage]);
    }

    /**
     * Score déclaré par un camp. Le même score de l'autre camp termine la rencontre ; un autre ouvre un litige.
     *
     * @param Fields $input `games`, `evidence_url` et `note`
     */
    public function report(Fields $match, Fields $tournament, int $slot, Identity $author, Fields $input): void
    {
        Matches::requireOpenStage($match);
        if (!\in_array($match->string('state'), ['live', 'reported', 'disputed'], true)) {
            throw Problem::conflict('completed' === $match->string('state') ? 'invalid-transition' : 'match-not-ready');
        }
        $ruleset = $tournament->json('ruleset');
        if (true === ($ruleset->values['evidence_required'] ?? false) && null === $input->optionalString('evidence_url')) {
            throw Problem::field('/evidence_url', 'Une capture est exigée.');
        }
        $games = $input->children('games');
        $this->checkGames($match, $tournament, $games);
        $this->check($match, $tournament, self::played($games));

        $id = $match->string('id');
        $this->db->run('DELETE FROM score_reports WHERE match_id = :id AND slot = :slot', ['id' => $id, 'slot' => $slot]);
        $this->db->insert('score_reports', [
            'id' => Db::id(), 'match_id' => $id, 'slot' => $slot, 'account_id' => $author->account,
            'games' => Json::list(array_map(static fn (Fields $game): array => $game->values, $games)),
            'evidence_url' => $input->optionalString('evidence_url'), 'note' => $input->optionalString('note') ?? '',
        ]);
        $others = $this->db->all('SELECT games FROM score_reports WHERE match_id = :id AND slot <> :slot', ['id' => $id, 'slot' => $slot]);
        $same = static fn (Fields $other): bool => self::values(self::reported($other)) === self::values($games);
        if (!array_all($others, $same)) {
            $this->db->update('matches', ['state' => 'disputed'], ['id' => $id]);
        } elseif ([] !== $others && self::confirmedByOpponent($ruleset)) {
            $this->record($match, $tournament, self::played($games), $games);
        } else {
            $this->db->update('matches', ['state' => 'reported'], ['id' => $id]);
        }
    }

    public static function confirmedByOpponent(Fields $ruleset): bool
    {
        return 'opponent' === ($ruleset->optionalString('confirmation') ?? 'opponent');
    }

    /** @return list<Fields> manches d'une déclaration */
    public static function reported(Fields $report): array
    {
        return new Fields(['games' => $report->json('games')->values])->children('games');
    }

    /**
     * @param list<Fields> $games
     *
     * @return list<list<int|null>>
     */
    private static function values(array $games): array
    {
        return array_map(static function (Fields $game): array {
            $values = [];
            foreach (array_keys($game->array('values')) as $i) {
                $values[] = new Fields($game->array('values'))->optionalInt((string) $i);
            }

            return $values;
        }, $games);
    }

    /** @param list<Fields> $games */
    public static function played(array $games): Result
    {
        return Result::played(self::values($games));
    }

    /** @param list<Fields> $games cartes et choix de chaque manche */
    public function checkGames(Fields $match, Fields $tournament, array $games): void
    {
        $slots = \count(Matches::slots($match));
        $totals = array_fill(0, $slots, 0);
        $game = $tournament->string('game_id');
        $kind = $tournament->json('ruleset')->optionalString('option_kind') ?? 'none';
        foreach ($games as $i => $played) {
            foreach (self::values([$played])[0] as $slot => $value) {
                $totals[$slot] = ($totals[$slot] ?? 0) + ($value ?? 0);
            }
            $map = $played->optionalString('map_id');
            if (null !== $map && null === $this->db->one('SELECT 1 FROM game_maps WHERE id = :id AND game_id = :game', ['id' => $map, 'game' => $game])) {
                throw Problem::field("/games/$i/map_id", 'Carte absente de ce jeu.');
            }
            $options = $played->array('option_ids');
            if ([] !== $options && \count($options) !== $slots) {
                throw Problem::field("/games/$i/option_ids", 'Un choix attendu par place.');
            }
            foreach ($options as $slot => $option) {
                if (null !== $option && null === $this->db->one(
                    'SELECT 1 FROM game_options WHERE id = :id AND game_id = :game AND kind = :kind',
                    ['id' => \is_string($option) ? $option : null, 'game' => $game, 'kind' => $kind],
                )) {
                    throw Problem::field("/games/$i/option_ids/$slot", 'Choix non prévu par ce tournoi.');
                }
            }
        }
        EngineException::unless(max([0, ...$totals]) <= self::MAXIMUM, ErrorCode::InvalidResult);
    }

    /** Vérifie un résultat sans l'enregistrer. */
    private function check(Fields $match, Fields $tournament, Result $result): void
    {
        $stage = $this->stage($match->string('stage_id'));
        if (self::isLadder($stage)) {
            LadderStore::score($match, $tournament->json('ruleset'), $result);
        } else {
            $this->stages->load($stage, $tournament->json('ruleset'))->engine->record($match->string('key'), $result);
        }
    }

    /**
     * Enregistre ou corrige un résultat, et tout ce qui en découle.
     *
     * @param list<Fields>|null $games manches à conserver ; null : forfait, les manches déjà saisies restent consultables
     */
    public function record(Fields $match, Fields $tournament, Result $result, ?array $games, ?string $at = null): void
    {
        $stage = $this->stage($match->string('stage_id'));
        $ruleset = $tournament->json('ruleset');
        self::requireOpen($stage);
        if (self::isLadder($stage)) {
            $this->ladders->record($match, $ruleset, $result, $at ?? self::now());
        } else {
            $board = $this->stages->load($stage, $ruleset);
            if ('completed' === $match->string('state')) {
                self::requireIdle($board, [$match->string('key')]);
            }
            $board->engine->record($match->string('key'), $result);
            $this->stages->save($board, $at);
        }
        if (null !== $games) {
            $this->writeGames($match->string('id'), $games);
        }
        if ('completed' === $match->string('state')) {
            // Une correction change la version même si l'issue reste la même.
            $this->db->update('matches', [], ['id' => $match->string('id')]);
        }
        $this->markRunning($stage->string('id'));
        if (self::isLadder($stage)) {
            $this->ladders->replay($stage, $ruleset);
        }
    }

    public static function now(): string
    {
        return new \DateTimeImmutable()->format('Y-m-d\TH:i:s.uP');
    }

    /** @param list<Fields> $games */
    private function writeGames(string $match, array $games): void
    {
        $this->db->run('DELETE FROM match_games WHERE match_id = :id', ['id' => $match]);
        $rows = $results = [];
        foreach ($games as $i => $game) {
            $rows[] = ['match_id' => $match, 'number' => $i + 1, 'map_id' => $game->optionalString('map_id')];
            $options = array_values($game->array('option_ids'));
            foreach (self::values([$game])[0] as $slot => $value) {
                $option = $options[$slot] ?? null;
                $results[] = [
                    'match_id' => $match, 'game_number' => $i + 1, 'slot' => $slot + 1, 'value' => $value, 'option_id' => \is_string($option) ? $option : null,
                ];
            }
        }
        $this->db->insertAll('match_games', $rows);
        $this->db->insertAll('game_results', $results);
    }

    /**
     * Refuse un changement en amont d'une rencontre en cours ; le moteur refuse déjà s'il y a un résultat.
     *
     * @param list<string> $keys
     */
    private static function requireIdle(Board $board, array $keys): void
    {
        foreach ($keys as $key) {
            foreach ($board->engine->dependents($key) as $dependent) {
                if (\in_array($board->matches[$dependent]->string('state'), ['live', 'reported', 'disputed'], true)) {
                    throw Problem::conflict('downstream-started');
                }
            }
        }
    }

    /** Ramène une rencontre à `ready` et efface ses scores. */
    public function reset(Fields $match, Fields $tournament): void
    {
        $stage = $this->stage($match->string('stage_id'));
        self::requireOpen($stage);
        $id = $match->string('id');
        $state = $match->string('state');
        if (!\in_array($state, ['live', 'reported', 'disputed', 'completed'], true)) {
            throw Problem::conflict('invalid-transition');
        }
        if ('completed' === $state && null === Matches::result($match)) {
            throw Problem::conflict('invalid-transition', 'Un bye ou un forfait dû à un retrait ne se rouvre pas.');
        }
        if (self::isLadder($stage)) {
            $this->ladders->reset($id, 'ready');
            $this->forfeitWithdrawn($stage, $tournament);
            $this->ladders->replay($stage, $tournament->json('ruleset'));

            return;
        }
        if ('completed' !== $state) {
            $this->ladders->reset($id, 'ready');

            return;
        }
        $board = $this->stages->load($stage, $tournament->json('ruleset'));
        self::requireIdle($board, [$match->string('key')]);
        $board->engine->reopen($match->string('key'));
        $this->stages->save($board);
    }

    public function cancel(Fields $match, Fields $tournament): void
    {
        $stage = $this->stage($match->string('stage_id'));
        self::requireOpen($stage);
        if (!self::isLadder($stage) || 'cancelled' === $match->string('state')) {
            throw Problem::conflict('invalid-transition', 'Seule une rencontre de ladder s\'annule.');
        }
        $this->ladders->reset($match->string('id'), 'cancelled');
        $this->ladders->replay($stage, $tournament->json('ruleset'));
    }

    /** Garde la trace d'une correction (domain.md, § 5.5). */
    public function logCorrection(Fields $before, Fields $after, string $account, string $reason): void
    {
        $view = static fn (Fields $match): string => Json::object(array_intersect_key(
            Matches::view($match),
            ['state' => 0, 'outcome' => 0, 'slots' => 0, 'games' => 0],
        ));
        $this->db->insert('match_corrections', [
            'id' => Db::id(), 'match_id' => $before->string('id'), 'account_id' => $account,
            'previous' => $view($before), 'current' => $view($after), 'reason' => $reason,
        ]);
    }

    // ── Participants ────────────────────────────────────────────────────────

    /** Abandon ou disqualification en cours de tournoi : les rencontres restantes deviennent des forfaits. */
    public function withdraw(string $entry, Fields $tournament): void
    {
        $ruleset = $tournament->json('ruleset');
        foreach ($this->openStages($entry) as $stage) {
            if ('pending' === $stage->string('state')) {
                $this->setStatus($stage, $entry, 'withdrawn');
            } elseif (self::isLadder($stage)) {
                $this->setStatus($stage, $entry, 'withdrawn');
                $this->cancelChallenges($stage->string('id'), $entry);
                $this->forfeitWithdrawn($stage, $tournament);
                $this->ladders->replay($stage, $ruleset);
            } else {
                $board = $this->stages->load($stage, $ruleset);
                $board->engine->withdraw($entry);
                $this->stages->save($board);
            }
        }
    }

    /** Annule une disqualification, tant que ses effets n'ont pas servi. */
    public function reinstate(string $entry, Fields $tournament): void
    {
        $stages = $this->openStages($entry);
        if ([] === $stages) {
            $excluded = $this->db->one(
                "SELECT 1 FROM stages s JOIN entries e ON e.tournament_id = s.tournament_id
                 WHERE e.id = :id AND s.state IN ('ready', 'running') AND ".self::HAD_PLACE,
                ['id' => $entry],
            );
            throw null === $excluded
                ? Problem::conflict('stage-complete', 'L\'étape de ce participant est terminée.')
                : Problem::conflict('stage-locked', 'Cette étape a été générée sans ce participant : il faut d\'abord annuler sa génération.');
        }
        foreach ($stages as $stage) {
            if ('pending' === $stage->string('state')) {
                $this->setStatus($stage, $entry, 'active');
                continue;
            }
            if (self::isLadder($stage)) {
                $this->setStatus($stage, $entry, 'active');
                foreach ($this->matches->ofStage($stage->string('id')) as $match) {
                    if (array_any(Matches::slots($match), static fn (Fields $slot): bool => $slot->optionalString('entry_id') === $entry && $slot->bool('auto_forfeit'))) {
                        $this->ladders->reset($match->string('id'), 'ready');
                    }
                }
                $this->forfeitWithdrawn($stage, $tournament);
                $this->ladders->replay($stage, $tournament->json('ruleset'));
                continue;
            }
            $board = $this->stages->load($stage, $tournament->json('ruleset'));
            $affected = array_filter($board->matches, static fn (Fields $match): bool => array_any(
                Matches::slots($match),
                static fn (Fields $slot): bool => $slot->optionalString('entry_id') === $entry && $slot->bool('auto_forfeit'),
            ));
            self::requireIdle($board, array_keys($affected));
            $board->engine->reinstate($entry);
            $this->stages->save($board);
        }
    }

    private function setStatus(Fields $stage, string $entry, string $status): void
    {
        $this->db->run('UPDATE stage_entries SET status = :status WHERE stage_id = :stage AND entry_id = :entry', [
            'status' => $status, 'stage' => $stage->string('id'), 'entry' => $entry,
        ]);
    }

    /** @return list<Fields> étapes non closes où figure ce participant */
    private function openStages(string $entry): array
    {
        return $this->db->all(
            "SELECT s.* FROM stages s JOIN stage_entries e ON e.stage_id = s.id WHERE e.entry_id = :entry AND s.state <> 'completed' ORDER BY s.position",
            ['entry' => $entry],
        );
    }

    /** Ladder : une rencontre ouverte d'un participant retiré est perdue par forfait. */
    private function forfeitWithdrawn(Fields $stage, Fields $tournament): void
    {
        $gone = array_map(static fn (Fields $row): string => $row->string('entry_id'), $this->db->all(
            "SELECT entry_id FROM stage_entries WHERE stage_id = :id AND status = 'withdrawn'",
            ['id' => $stage->string('id')],
        ));
        if ([] === $gone) {
            return;
        }
        foreach ($this->matches->ofStage($stage->string('id'), "AND m.state IN ('ready', 'live', 'reported', 'disputed') ORDER BY m.position") as $match) {
            $lost = [];
            foreach (Matches::slots($match) as $slot) {
                if (\in_array($slot->optionalString('entry_id'), $gone, true)) {
                    $lost[] = $slot->int('number');
                }
            }
            if ([] !== $lost) {
                $this->ladders->record($match, $tournament->json('ruleset'), Result::forfeit($lost), self::now(), true);
            }
        }
    }

    private function cancelChallenges(string $stage, ?string $entry = null): void
    {
        $this->db->run(
            "UPDATE challenges SET state = 'cancelled', updated_at = now() WHERE stage_id = :stage AND state = 'proposed'
             AND (CAST(:entry AS uuid) IS NULL OR CAST(:entry AS uuid) IN (challenger_entry_id, challenged_entry_id))",
            ['stage' => $stage, 'entry' => $entry],
        );
    }

    // ── Tournoi ─────────────────────────────────────────────────────────────

    /** Fige le classement final : les étapes les plus avancées d'abord, puis le rang dans l'étape. */
    public function complete(Fields $tournament): void
    {
        $id = $tournament->string('id');
        $stages = $this->db->all('SELECT * FROM stages WHERE tournament_id = :id ORDER BY position DESC', ['id' => $id]);
        if (!array_all($stages, static fn (Fields $stage): bool => 'completed' === $stage->string('state'))) {
            throw Problem::conflict('stage-not-complete');
        }
        $disqualified = array_map(
            static fn (Fields $row): string => $row->string('id'),
            $this->db->all("SELECT id FROM entries WHERE tournament_id = :id AND state = 'disqualified'", ['id' => $id]),
        );
        $final = [];
        foreach ($stages as $stage) {
            $ranks = array_diff_key($this->standings->ranks($stage->string('id')), $final, array_flip($disqualified));
            $before = \count($final);
            foreach ($ranks as $entry => $rank) {
                // Deux poules ont chacune un troisième : ils partagent la même place finale.
                $final[$entry] = $before + 1 + \count(array_filter($ranks, static fn (int $other): bool => $other < $rank));
            }
        }
        foreach ($final as $entry => $rank) {
            $this->db->update('entries', ['final_rank' => $rank], ['id' => $entry]);
        }
        $this->db->run("UPDATE entries SET state = 'finished', updated_at = now() WHERE tournament_id = :id AND state = 'active'", ['id' => $id]);
    }

    /** Annule les rencontres et les défis encore ouverts. */
    public function abandon(string $tournament): void
    {
        $this->db->run(
            "UPDATE matches m SET state = 'cancelled', version = m.version + 1, updated_at = now() FROM stages s
             WHERE s.id = m.stage_id AND s.tournament_id = :id AND m.state NOT IN ('completed', 'cancelled')",
            ['id' => $tournament],
        );
        foreach ($this->db->all('SELECT id FROM stages WHERE tournament_id = :id', ['id' => $tournament]) as $stage) {
            $this->cancelChallenges($stage->string('id'));
        }
    }
}
