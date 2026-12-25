<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Engine\GroupKind;
use App\Engine\StageType;
use App\Fields;
use App\Json;

/**
 * Classement d'une étape : calculé tant qu'elle est ouverte, figé dans `stage_standings` à sa clôture.
 *
 * @phpstan-type Line array{rank: int, entry: string, placement: array{int, int}|null, stats: array<string, int|bool>}
 */
final readonly class Standings
{
    private const array STATS = ['played', 'wins', 'draws', 'losses', 'points', 'game_diff', 'score_diff', 'buchholz', 'rating', 'inactive'];
    /** Groupe qui porte le classement commun d'un arbre. */
    private const array GROUPS = [
        'round_robin' => GroupKind::Pool,
        'single_elimination' => GroupKind::Winners,
        'double_elimination' => GroupKind::Winners,
        'swiss' => GroupKind::Swiss,
        'ffa_points' => GroupKind::Ffa,
        'ladder' => GroupKind::Ladder,
    ];

    public function __construct(private Db $db, private StageStore $stages, private LadderStore $ladders)
    {
    }

    /** @return array<string, mixed> */
    public function view(Fields $stage, Fields $ruleset): array
    {
        $id = $stage->string('id');
        $final = 'completed' === $stage->string('state');
        $lines = $final ? $this->stored($id) : [];
        if ([] === $lines && 'pending' !== $stage->string('state')) {
            $lines = $this->compute($stage, $ruleset);
        }
        $entries = [];
        foreach ($this->db->all(
            'SELECT s.entry_id, s.status, e.display_name FROM stage_entries s JOIN entries e ON e.id = s.entry_id WHERE s.stage_id = :id',
            ['id' => $id],
        ) as $row) {
            $entries[$row->string('entry_id')] = $row;
        }
        $groups = [];
        foreach ($lines as $number => $rows) {
            $groups[] = [
                'kind' => self::GROUPS[$stage->string('type')]->value,
                'number' => $number,
                'rows' => array_map(static fn (array $line): array => [
                    'rank' => $line['rank'],
                    'entry' => ['id' => $line['entry'], 'display_name' => $entries[$line['entry']]->string('display_name')],
                    'status' => $entries[$line['entry']]->string('status'),
                    ...null === $line['placement'] ? [] : ['placement' => ['from' => $line['placement'][0], 'to' => $line['placement'][1]]],
                    ...array_intersect_key($line['stats'], array_flip(self::STATS)),
                ], $rows),
            ];
        }

        return ['final' => $final, 'groups' => $groups];
    }

    /** @return array<int, list<Line>> par numéro de groupe */
    private function compute(Fields $stage, Fields $ruleset): array
    {
        $type = StageType::from($stage->string('type'));
        if (StageType::Ladder === $type) {
            $standing = $this->ladders->standings($stage, $ruleset);
            $lines = [];
            foreach ([[false, $standing->rows], [true, $standing->inactive]] as [$inactive, $rows]) {
                foreach ($rows as $row) {
                    $lines[] = ['rank' => \count($lines) + 1, 'entry' => $row->entry, 'placement' => null, 'stats' => LadderStore::stats($row) + ['inactive' => $inactive]];
                }
            }

            return [1 => $lines];
        }
        $bracket = GroupKind::Winners === self::GROUPS[$type->value];
        $groups = [];
        foreach ($this->stages->load($stage, $ruleset)->engine->standings() as $standing) {
            $groups[$standing->group] = [];
            foreach ($standing->rows as $row) {
                $groups[$standing->group][] = [
                    'rank' => $row->rank,
                    'entry' => $row->entry,
                    'placement' => $row->placement,
                    'stats' => $bracket ? [] : $row->stats + ['played' => $row->played],
                ];
            }
        }

        return $groups;
    }

    /** @return array<int, list<Line>> */
    private function stored(string $stage): array
    {
        $groups = [];
        foreach ($this->db->all(
            'SELECT t.*, g.number FROM stage_standings t JOIN stage_groups g ON g.id = t.group_id WHERE t.stage_id = :id ORDER BY g.number, t.rank',
            ['id' => $stage],
        ) as $row) {
            $from = $row->optionalInt('placement_from');
            $stats = [];
            foreach ($row->json('stats')->values as $name => $value) {
                if (\is_int($value) || \is_bool($value)) {
                    $stats[(string) $name] = $value;
                }
            }
            $groups[$row->int('number')][] = [
                'rank' => $row->int('rank'),
                'entry' => $row->string('entry_id'),
                'placement' => null === $from ? null : [$from, $row->optionalInt('placement_to') ?? $from],
                'stats' => $stats,
            ];
        }

        return $groups;
    }

    /** Fige le classement ; l'étape ne change plus tant qu'elle n'est pas rouverte. */
    public function store(Fields $stage, Fields $ruleset): void
    {
        $id = $stage->string('id');
        $this->drop($id);
        $kind = self::GROUPS[$stage->string('type')]->value;
        foreach ($this->compute($stage, $ruleset) as $number => $lines) {
            $group = $this->db->one('SELECT id FROM stage_groups WHERE stage_id = :id AND kind = :kind AND number = :number', [
                'id' => $id, 'kind' => $kind, 'number' => $number,
            ]) ?? throw new \LogicException('Groupe de classement absent.');
            foreach ($lines as $line) {
                $this->db->insert('stage_standings', [
                    'stage_id' => $id,
                    'group_id' => $group->string('id'),
                    'entry_id' => $line['entry'],
                    'rank' => $line['rank'],
                    'placement_from' => $line['placement'][0] ?? null,
                    'placement_to' => $line['placement'][1] ?? null,
                    'stats' => Json::object($line['stats']),
                ]);
            }
        }
    }

    public function drop(string $stage): void
    {
        $this->db->run('DELETE FROM stage_standings WHERE stage_id = :id', ['id' => $stage]);
    }

    /** @return array<string, int> rang de chaque participant dans l'étape close ; un palier d'arbre est partagé */
    public function ranks(string $stage): array
    {
        $ranks = [];
        foreach ($this->stored($stage) as $lines) {
            foreach ($lines as $line) {
                $ranks[$line['entry']] = $line['placement'][0] ?? $line['rank'];
            }
        }

        return $ranks;
    }
}
