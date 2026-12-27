<?php

declare(strict_types=1);

namespace App\Tournament;

use App\Db\Db;
use App\Engine\EngineException;

/** Applique les échéances à la première lecture ou écriture qui suit : aucune tâche planifiée n'est nécessaire. */
final readonly class Deadlines
{
    private const string REPORTS = <<<'SQL'
        SELECT m.id, r.games, to_char((r.created_at + make_interval(mins => (t.ruleset->>'auto_confirm_after')::int)) AT TIME ZONE 'UTC',
                                      'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS deadline
        FROM tournaments t JOIN stages s ON s.tournament_id = t.id JOIN matches m ON m.stage_id = s.id JOIN score_reports r ON r.match_id = m.id
        WHERE t.id = :id AND t.state = 'in_progress' AND s.state = 'running' AND m.state = 'reported'
          AND COALESCE(t.ruleset->>'confirmation', 'opponent') = 'opponent'
          AND r.created_at + make_interval(mins => (t.ruleset->>'auto_confirm_after')::int) <= now()
        ORDER BY r.created_at, m.id
        SQL;
    private const string CHALLENGES = <<<'SQL'
        SELECT c.id FROM challenges c JOIN stages s ON s.id = c.stage_id
        WHERE s.tournament_id = :id AND c.state = 'proposed' AND c.expires_at <= now()
        SQL;

    public function __construct(private Db $db, private Matches $matches, private Competition $competition)
    {
    }

    public function apply(string $tournament): void
    {
        $parameters = ['id' => $tournament];
        if ([] === $this->db->all(self::REPORTS, $parameters) && [] === $this->db->all(self::CHALLENGES, $parameters)) {
            return;
        }
        $this->db->atomic(function () use ($tournament, $parameters): void {
            $row = $this->db->one('SELECT * FROM tournaments WHERE id = :id FOR UPDATE', $parameters);
            if (null === $row) {
                return;
            }
            foreach ($this->db->all(self::REPORTS, $parameters) as $report) {
                $match = $this->matches->one($report->string('id'));
                $games = Competition::reported($report);
                try {
                    $this->competition->record($match, $row, Competition::played($games), $games, $report->string('deadline'));
                } catch (EngineException) {
                    // Score devenu impossible : un arbitre tranche.
                    $this->db->update('matches', ['state' => 'disputed'], ['id' => $match->string('id')]);
                }
            }
            $this->db->run("UPDATE challenges SET state = 'expired', updated_at = now() WHERE id IN (".self::CHALLENGES.')', ['id' => $tournament]);
        });
    }
}
