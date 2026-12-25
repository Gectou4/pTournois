<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Engine\Result;
use App\Fields;
use App\Http\Problem;

/** Lecture des rencontres avec leurs places, leurs manches et leur veto. */
final readonly class Matches
{
    /** Ordre du contrat : groupe, tour, position ; en une seule colonne, pour le curseur. */
    public const string ORDER = "concat_ws('-', array_position(ARRAY['pool', 'winners', 'losers', 'final', 'third_place', 'swiss', 'ffa', 'ladder'], g.kind),
        lpad(g.number::text, 6, '0'), lpad(m.round::text, 6, '0'), lpad(m.position::text, 10, '0')) COLLATE \"C\"";

    private const string MATCH = <<<'SQL'
        SELECT m.*, s.tournament_id, s.state AS stage_state, g.kind AS group_kind, g.number AS group_number,
               (SELECT json_agg(json_build_object(
                    'number', p.number, 'source_type', p.source_type, 'source_seed', p.source_seed, 'source_match_id', p.source_match_id,
                    'source_match_key', f.key, 'entry_id', p.entry_id, 'display_name', e.display_name, 'score', p.score, 'result', p.result,
                    'rank', p.rank, 'forfeited', p.forfeited, 'auto_forfeit', p.auto_forfeit) ORDER BY p.number)
                FROM match_slots p LEFT JOIN matches f ON f.id = p.source_match_id LEFT JOIN entries e ON e.id = p.entry_id
                WHERE p.match_id = m.id)::text AS slots,
               COALESCE((SELECT json_agg(json_build_object('number', n.number, 'map_id', n.map_id, 'results',
                    (SELECT json_agg(json_build_object('value', r.value, 'option_id', r.option_id) ORDER BY r.slot)
                     FROM game_results r WHERE r.match_id = n.match_id AND r.game_number = n.number)) ORDER BY n.number)
                FROM match_games n WHERE n.match_id = m.id), '[]')::text AS games,
               COALESCE((SELECT json_agg(json_build_object('step', v.step, 'slot', v.slot, 'action', v.action, 'map_id', v.map_id) ORDER BY v.step)
                FROM match_vetoes v WHERE v.match_id = m.id), '[]')::text AS vetoes
        FROM matches m JOIN stage_groups g ON g.id = m.group_id JOIN stages s ON s.id = m.stage_id
        SQL;

    public function __construct(private Db $db)
    {
    }

    public function one(string $id): Fields
    {
        return $this->db->one(self::MATCH.' WHERE m.id = :id', ['id' => $id]) ?? throw Problem::notFound();
    }

    /**
     * @param string                     $conditions écrites dans le code, après celle sur l'étape
     * @param array<string, scalar|null> $parameters
     *
     * @return list<Fields>
     */
    public function ofStage(string $stage, string $conditions = '', array $parameters = []): array
    {
        return $this->db->all(
            str_replace('SELECT m.*', 'SELECT m.*, '.self::ORDER.' AS sort', self::MATCH)." WHERE m.stage_id = :stage $conditions",
            ['stage' => $stage] + $parameters,
        );
    }

    /** @return list<Fields> */
    public static function slots(Fields $match): array
    {
        return new Fields(['slots' => $match->json('slots')->values])->children('slots');
    }

    /** @return list<Fields> */
    public static function games(Fields $match): array
    {
        return new Fields(['games' => $match->json('games')->values])->children('games');
    }

    /** @return list<list<int|null>> */
    public static function values(Fields $match): array
    {
        return array_map(
            static fn (Fields $game): array => array_map(static fn (Fields $result): ?int => $result->optionalInt('value'), $game->children('results')),
            self::games($match),
        );
    }

    /** Résultat enregistré par un joueur ou un arbitre ; ni un bye, ni un forfait dû à un retrait. */
    public static function result(Fields $match): ?Result
    {
        if ('played' === $match->optionalString('outcome')) {
            return Result::played(self::values($match));
        }
        $forfeits = [];
        foreach (self::slots($match) as $slot) {
            if ('completed' === $match->string('state') && $slot->bool('forfeited') && !$slot->bool('auto_forfeit')) {
                $forfeits[] = $slot->int('number');
            }
        }

        return [] === $forfeits ? null : Result::forfeit($forfeits);
    }

    /** Une rencontre de ladder non jouée survit à la clôture, pour une éventuelle réouverture. */
    public static function requireOpenStage(Fields $match): void
    {
        if ('completed' === $match->string('stage_state')) {
            throw Problem::conflict('stage-complete');
        }
    }

    /** Un bye ou un forfait dû à un retrait ne compte pas comme un début. */
    public static function hasStarted(Fields $match): bool
    {
        return \in_array($match->string('state'), ['live', 'reported', 'disputed'], true) || null !== self::result($match);
    }

    /** @return array<string, mixed> */
    public static function view(Fields $row): array
    {
        return [
            'id' => $row->string('id'),
            'stage_id' => $row->string('stage_id'),
            'key' => $row->string('key'),
            'group' => ['kind' => $row->string('group_kind'), 'number' => $row->int('group_number')],
            'round' => $row->int('round'),
            'position' => $row->int('position'),
            'best_of' => $row->int('best_of'),
            'state' => $row->string('state'),
            'outcome' => $row->optionalString('outcome'),
            'slots' => array_map(self::slot(...), self::slots($row)),
            'games' => array_map(self::game(...), self::games($row)),
            'vetoes' => $row->json('vetoes')->values,
            'scheduled_at' => $row->optionalTime('scheduled_at'),
            'completed_at' => $row->optionalTime('completed_at'),
            'version' => $row->int('version'),
        ];
    }

    /** @return array<string, mixed> */
    private static function slot(Fields $slot): array
    {
        $entry = $slot->optionalString('entry_id');

        return [
            'number' => $slot->int('number'),
            'source' => array_filter([
                'type' => $slot->string('source_type'),
                'seed' => $slot->optionalInt('source_seed'),
                'match_id' => $slot->optionalString('source_match_id'),
                'match_key' => $slot->optionalString('source_match_key'),
            ], static fn (mixed $value): bool => null !== $value),
            'entry' => null === $entry ? null : ['id' => $entry, 'display_name' => $slot->string('display_name')],
            'score' => $slot->optionalInt('score'),
            'result' => $slot->optionalString('result'),
            'rank' => $slot->optionalInt('rank'),
            'forfeited' => $slot->bool('forfeited'),
        ];
    }

    /** @return array<string, mixed> */
    private static function game(Fields $game): array
    {
        $results = $game->children('results');
        $options = array_map(static fn (Fields $result): ?string => $result->optionalString('option_id'), $results);

        return [
            'number' => $game->int('number'),
            'values' => array_map(static fn (Fields $result): ?int => $result->optionalInt('value'), $results),
            'map_id' => $game->optionalString('map_id'),
        ] + (array_any($options, static fn (?string $option): bool => null !== $option) ? ['option_ids' => $options] : []);
    }
}
