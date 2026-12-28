//! Défis d'un ladder (`formats/ladder.md`).

use bracket::{LadderConfig, text_enum};
use domain::{ChallengeId, ChallengeState, ConflictCode, EntryId, Identity, MatchId, Refusal, StageId, Timestamp, TournamentId};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, query, query_as, query_scalar};
use time::OffsetDateTime;

use crate::error::{Result, found};
use crate::page::{Page, Paging};
use crate::stages::{EntryRef, Stage};
use crate::tournaments::{Running, Tournament};
use crate::{Locked, entries, fresh, ladder, stages};

#[derive(Debug, Serialize)]
pub struct Challenge {
    pub id: ChallengeId,
    pub stage_id: StageId,
    pub challenger: EntryRef,
    pub challenged: EntryRef,
    /// Camp qui doit répondre.
    pub awaiting_entry_id: EntryId,
    pub state: ChallengeState,
    pub proposed_for: Timestamp,
    pub message: String,
    pub expires_at: Option<Timestamp>,
    pub match_id: Option<MatchId>,
    pub created_at: Timestamp,
}

#[derive(Debug, Deserialize)]
pub struct NewChallenge {
    pub challenged_entry_id: EntryId,
    pub proposed_for: Timestamp,
    #[serde(default)]
    pub message: String,
}

text_enum!(Action {
    Accept => "accept",
    Decline => "decline",
    Counter => "counter",
    Cancel => "cancel",
});

#[derive(Debug, Deserialize)]
pub struct Response {
    pub action: Action,
    pub proposed_for: Option<Timestamp>,
    pub message: Option<String>,
}

struct Row {
    id: ChallengeId,
    stage_id: StageId,
    challenger_id: EntryId,
    challenger_name: String,
    challenged_id: EntryId,
    challenged_name: String,
    awaiting_entry_id: EntryId,
    state: ChallengeState,
    proposed_for: Timestamp,
    message: String,
    expires_at: Option<Timestamp>,
    match_id: Option<MatchId>,
    created_at: Timestamp,
}

impl From<Row> for Challenge {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            stage_id: row.stage_id,
            challenger: EntryRef { id: row.challenger_id, display_name: row.challenger_name },
            challenged: EntryRef { id: row.challenged_id, display_name: row.challenged_name },
            awaiting_entry_id: row.awaiting_entry_id,
            state: row.state,
            proposed_for: row.proposed_for,
            message: row.message,
            expires_at: row.expires_at,
            match_id: row.match_id,
            created_at: row.created_at,
        }
    }
}

macro_rules! select {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            Row,
            r#"SELECT c.id AS "id: _", c.stage_id AS "stage_id: _", c.challenger_entry_id AS "challenger_id: _", a.display_name AS challenger_name,
                      c.challenged_entry_id AS "challenged_id: _", b.display_name AS challenged_name, c.awaiting_entry_id AS "awaiting_entry_id: _",
                      c.state AS "state: _", c.proposed_for AS "proposed_for: _", c.message, c.expires_at AS "expires_at: _",
                      c.match_id AS "match_id: _", c.created_at AS "created_at: _"
               FROM challenges c JOIN entries a ON a.id = c.challenger_entry_id JOIN entries b ON b.id = c.challenged_entry_id "# + $tail,
            $($arg),*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: ChallengeId) -> Result<Challenge> {
    Ok(found(select!("WHERE c.id = $1", id.0).fetch_optional(db).await?)?.into())
}

pub async fn tournament_of(db: &mut PgConnection, id: ChallengeId) -> Result<TournamentId> {
    let row = query_scalar!("SELECT s.tournament_id FROM challenges c JOIN stages s ON s.id = c.stage_id WHERE c.id = $1", id.0);
    found(row.fetch_optional(db).await?).map(TournamentId)
}

/// Défis d'un ladder, du plus récent au plus ancien.
pub async fn list(
    db: &mut PgConnection,
    stage: StageId,
    state: Option<ChallengeState>,
    entry: Option<EntryId>,
    paging: &Paging,
) -> Result<Page<Challenge>> {
    let (created_at, id) = paging.after::<(i64, ChallengeId)>()?.unzip();
    let rows = select!(
        "WHERE c.stage_id = $1 AND ($2::text IS NULL OR c.state = $2)
           AND ($3::uuid IS NULL OR $3 IN (c.challenger_entry_id, c.challenged_entry_id))
           AND ($4::timestamptz IS NULL OR (c.created_at, c.id) < ($4, $5::uuid))
         ORDER BY c.created_at DESC, c.id DESC LIMIT $6",
        stage.0,
        state.map(ChallengeState::as_str),
        entry.map(|id| id.0),
        created_at.and_then(Timestamp::from_micros).map(|date| date.0),
        id.map(|id| id.0),
        paging.rows()
    );
    let challenges = rows.fetch_all(db).await?.into_iter().map(Challenge::from).collect();
    paging.page(challenges, |challenge: &Challenge| (challenge.created_at.micros(), challenge.id))
}

/// Une étape d'un autre type n'a pas de défi.
pub fn require_ladder(stage: &Stage) -> Result<()> {
    if stage.is_ladder() {
        Ok(())
    } else {
        Err(ConflictCode::InvalidTransition.because("Cette étape n'est pas un ladder.").into())
    }
}

fn require_future(date: Timestamp) -> Result<(), Refusal> {
    if date.0 > OffsetDateTime::now_utc() { Ok(()) } else { Err(Refusal::field("/proposed_for", "La date doit être à venir.")) }
}

/// Délai de réponse, en heures ; la base ne donne pas d'échéance sans délai.
fn expiry(config: &LadderConfig) -> Option<i32> {
    config.challenge_expiry_hours.and_then(|hours| i32::try_from(hours).ok())
}

pub async fn create(
    db: &mut PgConnection,
    tournament: &Locked<Tournament>,
    stage: &Stage,
    me: &Identity,
    new: &NewChallenge,
) -> Result<ChallengeId> {
    let challenged = new.challenged_entry_id;
    let challenger = entries::own_in_stage(&mut *db, stage.id, me, challenged).await?.ok_or(Refusal::Forbidden)?;
    tournament.running()?;
    stage.require_open()?;
    let plays = query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM stage_entries WHERE stage_id = $1 AND entry_id = $2 AND status = 'active') AS "plays!""#,
        stage.id.0,
        challenged.0
    );
    if !plays.fetch_one(&mut *db).await? {
        return Err(Refusal::field("/challenged_entry_id", "Ce participant ne joue pas dans ce ladder.").into());
    }
    require_future(new.proposed_for)?;
    let config = ladder::config(stage)?;
    check_limits(&mut *db, stage.id, challenger, challenged, &config).await?;
    let id: ChallengeId = fresh();
    query!(
        "INSERT INTO challenges (id, stage_id, challenger_entry_id, challenged_entry_id, awaiting_entry_id, proposed_for, message, expires_at)
         VALUES ($1, $2, $3, $4, $4, $5, $6, now() + make_interval(hours => $7::int))",
        id.0,
        stage.id.0,
        challenger.0,
        challenged.0,
        new.proposed_for.0,
        new.message,
        expiry(&config)
    )
    .execute(db)
    .await?;
    Ok(id)
}

async fn check_limits(db: &mut PgConnection, stage: StageId, a: EntryId, b: EntryId, config: &LadderConfig) -> Result<()> {
    let known = query!(
        r#"WITH shared AS (
               SELECT m.state, m.completed_at FROM matches m JOIN match_slots x ON x.match_id = m.id AND x.entry_id = $2
               JOIN match_slots y ON y.match_id = m.id AND y.entry_id = $3 WHERE m.stage_id = $1
           ), open AS (
               SELECT challenger_entry_id AS c, challenged_entry_id AS d FROM challenges WHERE stage_id = $1 AND state = 'proposed'
           )
           SELECT EXISTS (SELECT 1 FROM open WHERE (c, d) IN (($2, $3), ($3, $2)))
                  OR EXISTS (SELECT 1 FROM shared WHERE state NOT IN ('completed', 'cancelled')) AS "is_open!",
                  GREATEST((SELECT count(*) FROM open WHERE $2 IN (c, d)), (SELECT count(*) FROM open WHERE $3 IN (c, d))) AS "open!",
                  (SELECT abs(p.rating - q.rating) FROM ladder_ratings p, ladder_ratings q
                   WHERE p.stage_id = $1 AND q.stage_id = $1 AND p.entry_id = $2 AND q.entry_id = $3) AS gap,
                  EXISTS (SELECT 1 FROM shared WHERE state = 'completed' AND completed_at > now() - make_interval(hours => $4::int)) AS "too_soon!""#,
        stage.0,
        a.0,
        b.0,
        config.rematch_cooldown_hours.and_then(|hours| i32::try_from(hours).ok())
    )
    .fetch_one(db)
    .await?;
    if known.is_open {
        return Err(ConflictCode::ChallengeAlreadyOpen.into());
    }
    if config.max_open_challenges.is_some_and(|limit| known.open >= i64::from(limit)) {
        return Err(ConflictCode::ChallengeLimitReached.into());
    }
    if let (Some(limit), Some(gap)) = (config.max_rating_gap, known.gap)
        && gap.unsigned_abs() > limit
    {
        return Err(ConflictCode::RatingGapTooLarge.into());
    }
    if known.too_soon {
        return Err(ConflictCode::RematchTooSoon.into());
    }
    Ok(())
}

/// Accepte, refuse, contre-propose ou annule un défi. Les droits passent avant l'état.
pub async fn respond(
    db: &mut PgConnection,
    tournament: &Locked<Tournament>,
    challenge: &Challenge,
    me: &Identity,
    response: &Response,
) -> Result<()> {
    let is_challenger = entries::is_controlled_by(&mut *db, challenge.challenger.id, me).await?;
    let is_challenged = entries::is_controlled_by(&mut *db, challenge.challenged.id, me).await?;
    let cancels = response.action == Action::Cancel;
    if !is_challenger && (cancels || !is_challenged) {
        return Err(Refusal::Forbidden.into());
    }
    if challenge.state != ChallengeState::Proposed {
        return Err(ConflictCode::InvalidTransition.into());
    }
    let running = tournament.running()?;
    let awaits_challenger = challenge.awaiting_entry_id == challenge.challenger.id;
    if !cancels && !(if awaits_challenger { is_challenger } else { is_challenged }) {
        return Err(ConflictCode::NotYourTurn.into());
    }
    let stage = stages::get(&mut *db, challenge.stage_id).await?;
    match response.action {
        Action::Accept => accept(&mut *db, running, &stage, challenge).await?,
        Action::Counter => {
            let date = response
                .proposed_for
                .ok_or_else(|| Refusal::field("/proposed_for", "Date obligatoire pour une contre-proposition."))?;
            require_future(date)?;
            let other = if awaits_challenger { &challenge.challenged } else { &challenge.challenger };
            // L'autre camp dispose à son tour du délai de réponse complet.
            query!(
                "UPDATE challenges SET proposed_for = $2, awaiting_entry_id = $3, expires_at = now() + make_interval(hours => $4::int) WHERE id = $1",
                challenge.id.0,
                date.0,
                other.id.0,
                expiry(&ladder::config(&stage)?)
            )
            .execute(&mut *db)
            .await?;
        }
        Action::Decline => set_state(&mut *db, challenge.id, ChallengeState::Declined).await?,
        Action::Cancel => set_state(&mut *db, challenge.id, ChallengeState::Cancelled).await?,
    }
    query!(
        "UPDATE challenges SET message = COALESCE($2, message), updated_at = now() WHERE id = $1",
        challenge.id.0,
        response.message
    )
    .execute(db)
    .await?;
    Ok(())
}

async fn accept(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage, challenge: &Challenge) -> Result<()> {
    stage.require_open()?;
    let sides = [challenge.challenger.id, challenge.challenged.id];
    let id = ladder::create_match(&mut *db, tournament, stage, tournament.ruleset.best_of, sides, challenge.proposed_for).await?;
    query!("UPDATE challenges SET state = 'accepted', match_id = $2 WHERE id = $1", challenge.id.0, id.0).execute(db).await?;
    Ok(())
}

async fn set_state(db: &mut PgConnection, id: ChallengeId, state: ChallengeState) -> Result<()> {
    query!("UPDATE challenges SET state = $2 WHERE id = $1", id.0, state.as_str()).execute(db).await?;
    Ok(())
}
