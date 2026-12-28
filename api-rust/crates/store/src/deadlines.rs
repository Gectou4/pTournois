//! Échéances, appliquées à la première lecture ou écriture qui suit : aucune tâche planifiée n'est nécessaire.

use domain::{Game, MatchId, MatchState, Refusal, Timestamp, TournamentId};
use sqlx::types::Json;
use sqlx::{PgConnection, query, query_scalar};

use crate::Locked;
use crate::competition::{played, record};
use crate::error::{Error, Result};
use crate::matches;
use crate::tournaments::Tournament;

/// Un score sans réponse ou un défi a dépassé son délai.
pub(crate) async fn are_due(db: &mut PgConnection, tournament: TournamentId) -> Result<bool> {
    let due = query_scalar!(
        r#"SELECT (EXISTS (
                SELECT 1 FROM tournaments t JOIN stages s ON s.tournament_id = t.id JOIN matches m ON m.stage_id = s.id
                JOIN score_reports r ON r.match_id = m.id
                WHERE t.id = $1 AND t.state = 'in_progress' AND s.state = 'running' AND m.state = 'reported'
                  AND COALESCE(t.ruleset->>'confirmation', 'opponent') = 'opponent'
                  AND r.created_at + make_interval(mins => (t.ruleset->>'auto_confirm_after')::int) <= now())
            OR EXISTS (
                SELECT 1 FROM challenges c JOIN stages s ON s.id = c.stage_id
                WHERE s.tournament_id = $1 AND c.state = 'proposed' AND c.expires_at <= now())) AS "due!""#,
        tournament.0
    );
    Ok(due.fetch_one(db).await?)
}

pub(crate) async fn apply(db: &mut PgConnection, tournament: &Locked<Tournament>) -> Result<()> {
    if let Ok(running) = tournament.running() {
        let reports = query!(
            r#"SELECT m.id AS "id: MatchId", r.games AS "games: Json<Vec<Game>>",
                      r.created_at + make_interval(mins => (t.ruleset->>'auto_confirm_after')::int) AS "deadline!: Timestamp"
               FROM tournaments t JOIN stages s ON s.tournament_id = t.id JOIN matches m ON m.stage_id = s.id
               JOIN score_reports r ON r.match_id = m.id
               WHERE t.id = $1 AND s.state = 'running' AND m.state = 'reported'
                 AND COALESCE(t.ruleset->>'confirmation', 'opponent') = 'opponent'
                 AND r.created_at + make_interval(mins => (t.ruleset->>'auto_confirm_after')::int) <= now()
               ORDER BY r.created_at, m.id"#,
            tournament.id.0
        );
        for report in reports.fetch_all(&mut *db).await? {
            let m = matches::get(&mut *db, report.id).await?;
            match record(&mut *db, running, &m, &played(&report.games), Some(&report.games), Some(report.deadline)).await {
                // Score devenu impossible : un arbitre tranche.
                Err(Error::Refused(Refusal::Engine(_))) => matches::set_state(&mut *db, m.id, MatchState::Disputed).await?,
                other => other?,
            }
        }
    }
    query!(
        "UPDATE challenges c SET state = 'expired', updated_at = now() FROM stages s
         WHERE s.id = c.stage_id AND s.tournament_id = $1 AND c.state = 'proposed' AND c.expires_at <= now()",
        tournament.id.0
    )
    .execute(db)
    .await?;
    Ok(())
}
