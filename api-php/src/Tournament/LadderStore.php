<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Engine\Duel;
use App\Engine\EngineException;
use App\Engine\ErrorCode;
use App\Engine\Ladder;
use App\Engine\LadderRow;
use App\Engine\LadderStanding;
use App\Engine\Options;
use App\Engine\Outcome;
use App\Engine\QualificationRule;
use App\Engine\Result;
use App\Engine\Score;
use App\Fields;

/** Ladder en base : ses rencontres viennent des défis et ses cotes du rejeu des résultats (formats/ladder.md). */
final readonly class LadderStore
{
    public function __construct(private Db $db, private Matches $matches)
    {
    }

    public function open(Fields $stage): void
    {
        $id = $stage->string('id');
        $this->db->insert('stage_groups', ['id' => Db::id(), 'stage_id' => $id, 'kind' => 'ladder', 'number' => 1]);
        $this->db->run(
            'INSERT INTO ladder_ratings (stage_id, entry_id, initial_rating, rating)
             SELECT stage_id, entry_id, CAST(:rating AS integer), CAST(:rating AS integer) FROM stage_entries WHERE stage_id = :stage ON CONFLICT DO NOTHING',
            ['stage' => $id, 'rating' => $stage->json('config')->optionalInt('initial_rating') ?? 1000],
        );
    }

    public function join(Fields $stage, string $entry): void
    {
        $id = $stage->string('id');
        $this->db->run(
            'INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed)
             SELECT CAST(:stage AS uuid), CAST(:entry AS uuid), CAST(:tournament AS uuid), COALESCE(max(seed), 0) + 1 FROM stage_entries WHERE stage_id = CAST(:stage AS uuid)',
            ['stage' => $id, 'entry' => $entry, 'tournament' => $stage->string('tournament_id')],
        );
        $rating = $stage->json('config')->optionalInt('initial_rating') ?? 1000;
        $this->db->insert('ladder_ratings', ['stage_id' => $id, 'entry_id' => $entry, 'initial_rating' => $rating, 'rating' => $rating]);
    }

    /** @return string identifiant de la rencontre créée */
    public function createMatch(Fields $stage, int $bestOf, string $entryA, string $entryB, string $scheduledAt): string
    {
        $stageId = $stage->string('id');
        $group = $this->db->one("SELECT id FROM stage_groups WHERE stage_id = :id AND kind = 'ladder'", ['id' => $stageId]) ?? throw new \LogicException('Ladder sans groupe.');
        $number = 1 + ($this->db->one('SELECT max(position) AS last FROM matches WHERE stage_id = :id', ['id' => $stageId])?->optionalInt('last') ?? 0);
        $id = Db::id();
        $this->db->insert('matches', [
            'id' => $id, 'stage_id' => $stageId, 'group_id' => $group->string('id'), 'key' => "D-M$number", 'round' => 1, 'position' => $number,
            'best_of' => $bestOf, 'state' => 'ready', 'scheduled_at' => $scheduledAt,
        ]);
        foreach ([$entryA, $entryB] as $i => $entry) {
            $this->db->insert('match_slots', ['match_id' => $id, 'stage_id' => $stageId, 'number' => $i + 1, 'source_type' => 'entry', 'entry_id' => $entry]);
        }

        return $id;
    }

    /** Vérifie un résultat sans rien écrire. */
    public static function score(Fields $match, Fields $ruleset, Result $result): Score
    {
        EngineException::unless(!\in_array($match->string('state'), ['pending', 'cancelled'], true), ErrorCode::MatchNotReady);

        return Score::of(Rules::engine($ruleset), $match->int('best_of'), $result, true);
    }

    public function record(Fields $match, Fields $ruleset, Result $result, string $at, bool $automatic = false): void
    {
        $score = self::score($match, $ruleset, $result);
        $id = $match->string('id');
        $columns = ['state' => 'completed', 'outcome' => $score->outcome->value];
        if ('completed' !== $match->string('state')) {
            $columns['completed_at'] = $at;
        }
        if (null === $match->optionalInt('validation_no')) {
            $columns['validation_no'] = 1 + ($this->db->one(
                'SELECT max(validation_no) AS last FROM matches WHERE stage_id = :id',
                ['id' => $match->string('stage_id')],
            )?->optionalInt('last') ?? 0);
        }
        $this->db->update('matches', $columns, ['id' => $id]);
        foreach ([0, 1] as $i) {
            $forfeited = \in_array($i + 1, $result->forfeits, true);
            $this->db->update('match_slots', [
                'score' => $score->score[$i],
                'result' => match (true) {
                    Outcome::DoubleForfeit === $score->outcome => 'loss',
                    null === $score->winner => 'draw',
                    default => $score->winner === $i ? 'win' : 'loss',
                },
                'forfeited' => $forfeited,
                'auto_forfeit' => $forfeited && $automatic,
            ], ['match_id' => $id, 'number' => $i + 1]);
        }
    }

    /** Vide une rencontre ; elle garde son numéro de validation, donc sa place dans le rejeu. */
    public function reset(string $match, string $state): void
    {
        $this->db->update('matches', ['state' => $state, 'outcome' => null, 'started_at' => null, 'completed_at' => null], ['id' => $match]);
        $this->db->run('UPDATE match_slots SET score = NULL, result = NULL, forfeited = false, auto_forfeit = false WHERE match_id = :id', ['id' => $match]);
        $this->db->run('DELETE FROM match_games WHERE match_id = :id', ['id' => $match]);
        $this->db->run('DELETE FROM score_reports WHERE match_id = :id', ['id' => $match]);
    }

    /** Rejoue toutes les rencontres et enregistre les cotes. */
    public function replay(Fields $stage, Fields $ruleset): void
    {
        foreach ($this->load($stage, $ruleset)->ratings() as $row) {
            $this->db->run(
                'UPDATE ladder_ratings SET rating = :rating, wins = :wins, draws = :draws, losses = :losses, last_played_at = CAST(:last AS timestamptz)
                 WHERE stage_id = :stage AND entry_id = :entry
                   AND (rating, wins, draws, losses, last_played_at) IS DISTINCT FROM (:rating, :wins, :draws, :losses, CAST(:last AS timestamptz))',
                [
                    'stage' => $stage->string('id'), 'entry' => $row->entry, 'rating' => $row->rating,
                    'wins' => $row->wins, 'draws' => $row->draws, 'losses' => $row->losses,
                    'last' => $row->lastPlayedAt?->format('Y-m-d\TH:i:s.uP'),
                ],
            );
        }
    }

    private function load(Fields $stage, Fields $ruleset): Ladder
    {
        $entries = $initial = [];
        foreach ($this->ratings($stage) as $row) {
            $entries[] = $row->string('entry_id');
            $initial[$row->string('entry_id')] = $row->int('initial_rating');
        }
        // `rated = false` : historique importé, hors calcul.
        $duels = [];
        foreach ($this->matches->ofStage($stage->string('id'), "AND m.state = 'completed' AND m.rated ORDER BY m.validation_no") as $row) {
            $result = Matches::result($row) ?? self::automaticForfeit($row);
            [$a, $b] = array_map(static fn (Fields $slot): string => $slot->string('entry_id'), Matches::slots($row)) + ['', ''];
            $duels[$row->string('key')] = new Duel($a, $b, $result, new \DateTimeImmutable($row->string('completed_at')));
        }

        return new Ladder(new Options($stage->json('config')->values), $entries, Rules::engine($ruleset), $initial, $duels);
    }

    private static function automaticForfeit(Fields $row): Result
    {
        return Result::forfeit(array_keys(array_filter(
            array_column(array_map(static fn (Fields $slot): array => [$slot->int('number'), $slot->bool('forfeited')], Matches::slots($row)), 1, 0),
        )));
    }

    /** @return list<Fields> */
    private function ratings(Fields $stage): array
    {
        return $this->db->all(
            'SELECT s.entry_id, s.status, r.initial_rating, r.joined_at FROM stage_entries s JOIN ladder_ratings r USING (stage_id, entry_id)
             WHERE s.stage_id = :id ORDER BY s.seed',
            ['id' => $stage->string('id')],
        );
    }

    public function standings(Fields $stage, Fields $ruleset): LadderStanding
    {
        [$joined, $withdrawn] = $this->members($stage);

        return $this->load($stage, $ruleset)->standings(new \DateTimeImmutable(), $joined, $withdrawn);
    }

    /** @return list<string> */
    public function qualifiers(Fields $stage, Fields $ruleset, QualificationRule $rule): array
    {
        [$joined, $withdrawn] = $this->members($stage);
        $ladder = $this->load($stage, $ruleset);
        $ladder->close();

        return $ladder->qualifiers($rule, new \DateTimeImmutable(), $joined, $withdrawn);
    }

    /** @return array{array<string, \DateTimeImmutable>, list<string>} */
    private function members(Fields $stage): array
    {
        $joined = $withdrawn = [];
        foreach ($this->ratings($stage) as $row) {
            $joined[$row->string('entry_id')] = new \DateTimeImmutable($row->string('joined_at'));
            if ('withdrawn' === $row->string('status')) {
                $withdrawn[] = $row->string('entry_id');
            }
        }

        return [$joined, $withdrawn];
    }

    /** @return array<string, int> */
    public static function stats(LadderRow $row): array
    {
        return [
            'played' => $row->wins + $row->draws + $row->losses,
            'wins' => $row->wins,
            'draws' => $row->draws,
            'losses' => $row->losses,
            'rating' => $row->rating,
        ];
    }
}
