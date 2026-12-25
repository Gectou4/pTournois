<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Engine\Encounter;
use App\Engine\EncounterState;
use App\Engine\GroupKind;
use App\Engine\Outcome;
use App\Engine\Slot;
use App\Engine\Snapshot;
use App\Engine\Source;
use App\Engine\SourceType;
use App\Engine\StageFactory;
use App\Engine\StageType;
use App\Fields;

/**
 * Relie le moteur à la base. Le tournoi doit être verrouillé avant une écriture.
 *
 * Le moteur ignore `live`, `reported` et `disputed` : pour lui, la rencontre est prête.
 */
final readonly class StageStore
{
    private const array OPEN = ['ready', 'live', 'reported', 'disputed'];

    public function __construct(private Db $db, private Matches $matches)
    {
    }

    /** @param Fields $ruleset ruleset du tournoi */
    public function load(Fields $stage, Fields $ruleset): Board
    {
        $type = StageType::from($stage->string('type'));
        $status = $pools = [];
        foreach ($this->db->all(
            'SELECT s.entry_id, s.status, g.number FROM stage_entries s LEFT JOIN stage_groups g ON g.id = s.group_id WHERE s.stage_id = :id ORDER BY s.seed',
            ['id' => $stage->string('id')],
        ) as $row) {
            $status[$row->string('entry_id')] = $row->string('status');
            $pool = $row->optionalInt('number');
            if (null !== $pool) {
                $pools[$pool][] = $row->string('entry_id');
            }
        }
        ksort($pools);
        $engine = StageFactory::create($type, $stage->json('config')->values, array_keys($status), Rules::engine($ruleset));

        $matches = $encounters = $results = [];
        $withdrawn = array_map(static fn (): array => [], array_intersect($status, ['withdrawn']));
        $rows = $this->matches->ofStage($stage->string('id'), 'ORDER BY sort');
        foreach ($rows as $row) {
            $key = $row->string('key');
            $matches[$key] = $row;
            $encounters[] = self::encounter($row);
            $result = Matches::result($row);
            if (null !== $result) {
                $results[$key] = $result;
            }
            foreach (Matches::slots($row) as $slot) {
                $entry = $slot->optionalString('entry_id');
                if (null !== $entry && isset($withdrawn[$entry]) && \in_array($row->string('state'), ['completed', 'cancelled'], true) && !$slot->bool('auto_forfeit')) {
                    $withdrawn[$entry][] = $key;
                }
            }
        }
        if ([] !== $encounters) {
            $engine->restore(new Snapshot($encounters, $results, $withdrawn, array_values($pools)));
        }

        return new Board($stage, $type, $engine, $matches, $status);
    }

    private static function encounter(Fields $row): Encounter
    {
        $slots = [];
        foreach (Matches::slots($row) as $slot) {
            $slots[] = match (SourceType::from($slot->string('source_type'))) {
                SourceType::Seed => new Slot(Source::seed($slot->int('source_seed'))),
                SourceType::Winner => new Slot(Source::winner($slot->string('source_match_key'))),
                SourceType::Loser => new Slot(Source::loser($slot->string('source_match_key'))),
                SourceType::Entry => new Slot(Source::entry(), $slot->string('entry_id')),
                SourceType::Empty => new Slot(Source::empty(), Slot::EMPTY),
            };
        }
        if ([] === $slots) {
            throw new \LogicException(\sprintf('La rencontre %s n\'a aucune place.', $row->string('key')));
        }
        $kind = GroupKind::from($row->string('group_kind'));

        return new Encounter(
            $row->string('key'),
            $kind,
            // La base range tous les heats dans un groupe ; le moteur les numérote.
            GroupKind::Ffa === $kind ? $row->int('position') : $row->int('group_number'),
            $row->int('round'),
            $row->int('position'),
            $row->int('best_of'),
            $slots,
        );
    }

    /** @param string|null $completedAt fin des rencontres qui se terminent ; maintenant par défaut */
    public function save(Board $board, ?string $completedAt = null): void
    {
        $at = $completedAt ?? new \DateTimeImmutable()->format('Y-m-d\TH:i:s.uP');
        $groups = $this->groups($board);
        $ids = array_map(static fn (Fields $row): string => $row->string('id'), $board->matches);
        $new = $slots = [];
        $encounters = $board->engine->encounters();
        foreach ($encounters as $encounter) {
            if (!isset($ids[$encounter->key])) {
                $ids[$encounter->key] = Db::id();
                $done = EncounterState::Completed === $encounter->state;
                $new[] = [
                    'id' => $ids[$encounter->key],
                    'stage_id' => $board->stage->string('id'),
                    'group_id' => $groups[self::group($encounter)],
                    'key' => $encounter->key,
                    'round' => $encounter->round,
                    'position' => $encounter->position,
                    'best_of' => $encounter->bestOf,
                    'state' => $encounter->state->value,
                    'outcome' => $encounter->outcome?->value,
                    'rated' => true,
                    'completed_at' => $done ? $at : null,
                    'version' => 1,
                    'created_at' => $at,
                    'updated_at' => $at,
                ];
            }
        }
        $snapshot = $board->engine->snapshot();
        foreach ($encounters as $encounter) {
            $places = self::places($encounter, $snapshot, $ids);
            $row = $board->matches[$encounter->key] ?? null;
            if (null !== $row) {
                $this->update($row, $encounter, $places, $at);
                continue;
            }
            foreach ($places as $number => $place) {
                $slots[] = ['match_id' => $ids[$encounter->key], 'stage_id' => $board->stage->string('id'), 'number' => $number] + $place;
            }
        }
        $this->db->insertAll('matches', $new);
        $this->db->insertAll('match_slots', $slots);
        $this->saveStatus($board, $snapshot);
    }

    /** @return array<string, string> identifiant par groupe */
    private function groups(Board $board): array
    {
        $stage = $board->stage->string('id');
        $groups = [];
        foreach ($this->db->all('SELECT * FROM stage_groups WHERE stage_id = :id', ['id' => $stage]) as $row) {
            $groups[$row->string('kind').' '.$row->int('number')] = $row->string('id');
        }
        foreach ($board->engine->encounters() as $encounter) {
            $group = self::group($encounter);
            if (!isset($groups[$group])) {
                $groups[$group] = Db::id();
                [$kind, $number] = explode(' ', $group);
                $this->db->insert('stage_groups', ['id' => $groups[$group], 'stage_id' => $stage, 'kind' => $kind, 'number' => (int) $number]);
            }
        }
        // Chaque participant garde sa poule, même sans rencontre.
        if ([] === $board->matches) {
            foreach ($board->engine->snapshot()->pools as $i => $pool) {
                foreach ($pool as $entry) {
                    $this->db->run('UPDATE stage_entries SET group_id = :group WHERE stage_id = :stage AND entry_id = :entry', [
                        'group' => $groups['pool '.($i + 1)], 'stage' => $stage, 'entry' => $entry,
                    ]);
                }
            }
        }

        return $groups;
    }

    private static function group(Encounter $encounter): string
    {
        return $encounter->kind->value.' '.(GroupKind::Ffa === $encounter->kind ? 1 : $encounter->number);
    }

    /**
     * @param array<string, string> $ids par clé de rencontre
     *
     * @return array<int, array{source_type: string, source_seed: int|null, source_match_id: string|null, entry_id: string|null, score: int|null, result: string|null, rank: int|null, forfeited: bool, auto_forfeit: bool}> par numéro
     */
    private static function places(Encounter $encounter, Snapshot $snapshot, array $ids): array
    {
        $done = EncounterState::Completed === $encounter->state;
        $forfeits = ($snapshot->results[$encounter->key] ?? null)->forfeits ?? [];
        $places = [];
        foreach ($encounter->slots as $i => $slot) {
            $entry = $slot->isEmpty() ? null : $slot->entry;
            $gone = null !== $entry && isset($snapshot->withdrawn[$entry]) && !\in_array($encounter->key, $snapshot->withdrawn[$entry], true)
                && ($done || EncounterState::Ready === $encounter->state);
            $places[$i + 1] = [
                'source_type' => $slot->source->type->value,
                'source_seed' => $slot->source->seed,
                'source_match_id' => null === $slot->source->match ? null : $ids[$slot->source->match],
                'entry_id' => $entry,
                'score' => $done ? $slot->score : null,
                'result' => $done && null !== $entry ? self::outcome($encounter, $entry) : null,
                'rank' => $slot->rank,
                'forfeited' => $gone || ($done && \in_array($i + 1, $forfeits, true)),
                'auto_forfeit' => $gone,
            ];
        }

        return $places;
    }

    private static function outcome(Encounter $encounter, string $entry): ?string
    {
        return match (true) {
            GroupKind::Ffa === $encounter->kind, Outcome::Bye === $encounter->outcome => null,
            $encounter->winner === $entry => 'win',
            null === $encounter->winner => 'draw',
            default => 'loss',
        };
    }

    /** @param array<int, array<string, scalar|null>> $places */
    private function update(Fields $row, Encounter $encounter, array $places, string $at): void
    {
        $id = $row->string('id');
        $before = $moved = $changed = [];
        foreach (Matches::slots($row) as $slot) {
            $before[$slot->int('number')] = $slot;
        }
        foreach ($places as $number => $place) {
            $old = $before[$number]->values;
            if (array_any($place, static fn (mixed $value, string $name): bool => $value !== ($old[$name] ?? null))) {
                $changed[$number] = $place;
                if ($place['entry_id'] !== $old['entry_id']) {
                    $moved[] = $number;
                }
            }
        }
        $was = $row->string('state');
        $open = EncounterState::Ready === $encounter->state;
        $state = $open && [] === $moved && \in_array($was, self::OPEN, true) ? $was : $encounter->state->value;
        $outcome = $encounter->outcome?->value;
        if ([] === $changed && $state === $was && $outcome === $row->optionalString('outcome')) {
            return;
        }
        $done = EncounterState::Completed === $encounter->state;
        $columns = ['state' => $state, 'outcome' => $outcome, 'completed_at' => $done ? ('completed' === $was ? $row->optionalString('completed_at') : $at) : null];
        if ($state !== $was && !$done) {
            $columns['started_at'] = null;
            $this->db->run('DELETE FROM match_games WHERE match_id = :id', ['id' => $id]);
            $this->db->run('DELETE FROM score_reports WHERE match_id = :id', ['id' => $id]);
        }
        $this->db->update('matches', $columns, ['id' => $id]);
        if ([] !== $moved) {
            // Libère les places avant de les remplir : deux participants peuvent s'échanger.
            $this->db->run('DELETE FROM match_vetoes WHERE match_id = :id', ['id' => $id]);
            $this->db->run("UPDATE match_slots SET entry_id = NULL WHERE match_id = :id AND source_type IN ('seed', 'winner', 'loser')", ['id' => $id]);
        }
        foreach ([] === $moved ? $changed : $places as $number => $place) {
            $this->db->update('match_slots', $place, ['match_id' => $id, 'number' => $number]);
        }
    }

    private function saveStatus(Board $board, Snapshot $snapshot): void
    {
        foreach (self::status($board, $snapshot) as $entry => $status) {
            if ($status !== $board->status[$entry]) {
                $this->db->run('UPDATE stage_entries SET status = :status WHERE stage_id = :stage AND entry_id = :entry', [
                    'status' => $status, 'stage' => $board->stage->string('id'), 'entry' => $entry,
                ]);
            }
        }
    }

    /** @return array<string, string> par participant */
    private static function status(Board $board, Snapshot $snapshot): array
    {
        $status = array_fill_keys(array_keys($board->status), 'active');
        if (StageType::Swiss === $board->type) {
            foreach ($board->engine->standings()[0]->rows as $row) {
                $status[$row->entry] = $row->status->value ?? 'active';
            }
        } elseif (StageType::RoundRobin !== $board->type) {
            $status = self::knockout($board, $status);
        }
        foreach (array_keys($snapshot->withdrawn) as $entry) {
            $status[$entry] = 'withdrawn';
        }

        return $status;
    }

    /**
     * Arbre : éliminé après une défaite, sans autre rencontre. FFA : absent du tour en cours.
     *
     * @param array<string, string> $status
     *
     * @return array<string, string>
     */
    private static function knockout(Board $board, array $status): array
    {
        $open = $lost = $round = [];
        $last = 0;
        foreach ($board->engine->encounters() as $encounter) {
            $last = max($last, $encounter->round);
            foreach ($encounter->present() as $entry) {
                $round[$entry] = max($round[$entry] ?? 0, $encounter->round);
                if (!$encounter->state->isOver()) {
                    $open[$entry] = true;
                } elseif (EncounterState::Completed === $encounter->state && $encounter->winner !== $entry) {
                    $lost[$entry] = true;
                } else {
                    unset($lost[$entry]);
                }
            }
        }
        foreach (array_keys($status) as $entry) {
            $out = StageType::FfaPoints === $board->type
                ? ($round[$entry] ?? $last) < $last
                : isset($lost[$entry]) && !isset($open[$entry]);
            $status[$entry] = $out ? 'eliminated' : 'active';
        }

        return $status;
    }

    /** Retire les rencontres du dernier tour. */
    public function dropRound(string $stage, int $round): void
    {
        $this->db->run('DELETE FROM matches WHERE stage_id = :stage AND round = :round', ['stage' => $stage, 'round' => $round]);
    }

    /** Revient à une étape sans rencontre. */
    public function clear(string $stage): void
    {
        $this->db->run("UPDATE stage_entries SET group_id = NULL, status = CASE status WHEN 'withdrawn' THEN status ELSE 'active' END WHERE stage_id = :id", ['id' => $stage]);
        $this->db->run('DELETE FROM stage_groups WHERE stage_id = :id', ['id' => $stage]);
    }
}
