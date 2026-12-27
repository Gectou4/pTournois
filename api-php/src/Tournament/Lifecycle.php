<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Fields;
use App\Http\Problem;

/** États d'un tournoi (domain.md, § 5.1). Le tournoi est verrouillé par l'appelant. */
final readonly class Lifecycle
{
    private const array TRANSITIONS = [
        'draft' => ['registration_open', 'cancelled'],
        'registration_open' => ['registration_closed', 'cancelled'],
        'registration_closed' => ['registration_open', 'in_progress', 'cancelled'],
        'in_progress' => ['completed', 'cancelled'],
        'completed' => [],
        'cancelled' => [],
    ];

    public function __construct(private Db $db, private Competition $competition)
    {
    }

    public function move(Fields $tournament, string $to, ?string $reason): void
    {
        if (!\in_array($to, self::TRANSITIONS[$tournament->string('state')] ?? [], true)) {
            throw Problem::conflict('invalid-transition');
        }
        if ('cancelled' === $to && null === $reason) {
            throw Problem::field('/reason', 'Motif obligatoire.');
        }
        $id = $tournament->string('id');
        $columns = ['state' => $to];
        switch ($to) {
            case 'registration_open':
                $this->checkStages($tournament);
                break;
            case 'in_progress':
                $this->start($tournament);
                $columns['started_at'] = Competition::now();
                break;
            case 'completed':
                $this->competition->complete($tournament);
                $columns['completed_at'] = Competition::now();
                break;
            case 'cancelled':
                $this->competition->abandon($id);
                $columns['cancel_reason'] = $reason;
                break;
        }
        $this->db->update('tournaments', $columns, ['id' => $id]);
    }

    /** @return non-empty-list<Fields> */
    private function checkStages(Fields $tournament): array
    {
        $stages = $this->db->all('SELECT * FROM stages WHERE tournament_id = :id ORDER BY position', ['id' => $tournament->string('id')]);
        if ([] === $stages) {
            throw Problem::conflict('invalid-transition', 'Le tournoi n\'a aucune étape.');
        }
        Rules::checkStored($stages, $tournament->json('ruleset'));

        return $stages;
    }

    /** Clôt le pointage, fige noms et rosters, numérote les seeds et génère la première étape. */
    private function start(Fields $tournament): void
    {
        $id = $tournament->string('id');
        $stages = $this->checkStages($tournament);
        $closes = $tournament->optionalString('check_in_closes_at');
        if (null !== $closes) {
            if (new \DateTimeImmutable($closes) > new \DateTimeImmutable()) {
                throw Problem::conflict('invalid-transition', 'Le pointage n\'est pas terminé.');
            }
            $this->db->run(
                "WITH absent AS (UPDATE entries SET state = 'withdrawn', state_reason = 'Absent au pointage', seed = NULL, updated_at = now()
                                 WHERE tournament_id = :id AND state = 'accepted' RETURNING id)
                 UPDATE entry_members SET active = false WHERE entry_id IN (SELECT id FROM absent)",
                ['id' => $id],
            );
        }
        $short = $this->db->all(
            "SELECT e.display_name FROM entries e WHERE e.tournament_id = :id AND e.state IN ('accepted', 'checked_in')
               AND (SELECT count(*) FROM entry_members m WHERE m.entry_id = e.id AND m.role = 'starter') < :size ORDER BY e.created_at LIMIT 10",
            ['id' => $id, 'size' => $tournament->json('ruleset')->int('roster_size')],
        );
        if ([] !== $short) {
            throw Problem::conflict('not-enough-entries', 'Rosters incomplets : '.implode(', ', array_map(static fn (Fields $row): string => $row->string('display_name'), $short)).'.');
        }
        $this->db->run(
            "UPDATE entries e SET state = 'active', updated_at = now(),
                    display_name = COALESCE((SELECT handle FROM players WHERE id = e.player_id), (SELECT name FROM teams WHERE id = e.team_id), e.display_name)
             WHERE e.tournament_id = :id AND e.state IN ('accepted', 'checked_in')",
            ['id' => $id],
        );
        $this->competition->setSeeds($stages[0], $this->renumber($id, ['active']));
        $this->competition->generate($stages[0], $tournament);
    }

    /**
     * Donne à ces participants les seeds 1 à n, sans changer leur ordre ; ceux qui n'en ont pas suivent, par inscription.
     *
     * @param list<string> $states
     *
     * @return list<string> par seed
     */
    public function renumber(string $tournament, array $states): array
    {
        $entries = array_map(static fn (Fields $row): string => $row->string('id'), $this->db->all(
            "SELECT id FROM entries WHERE tournament_id = :id AND state = ANY (string_to_array(:states, ',')) ORDER BY seed NULLS LAST, created_at, id",
            ['id' => $tournament, 'states' => implode(',', $states)],
        ));
        $this->writeSeeds($tournament, $entries);

        return $entries;
    }

    /** @param list<string> $entries par seed */
    public function writeSeeds(string $tournament, array $entries): void
    {
        $this->db->run('UPDATE entries SET seed = NULL WHERE tournament_id = :id AND seed IS NOT NULL', ['id' => $tournament]);
        $this->db->run(
            "UPDATE entries e SET seed = n.seed, updated_at = now()
             FROM unnest(string_to_array(:entries, ',')::uuid[]) WITH ORDINALITY AS n (id, seed) WHERE e.id = n.id AND e.tournament_id = :id",
            ['id' => $tournament, 'entries' => implode(',', $entries)],
        );
    }
}
