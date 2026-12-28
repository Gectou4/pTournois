//! Ladder en base : ses rencontres viennent des défis et ses cotes du rejeu des résultats (`formats/ladder.md`).

use std::collections::{BTreeSet, HashMap};

use bracket::{
    Duel, EngineError, EntryStatus, Key, Ladder, LadderConfig, LadderRow, LadderStanding, MatchResult, Outcome, Score, Seed,
    StageConfig,
};
use domain::{EntryId, GroupId, MatchId, MatchState, Ruleset, SlotResult, Timestamp};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{PgConnection, query, query_scalar};
use time::OffsetDateTime;

use crate::error::{Error, Result};
use crate::fresh;
use crate::matches::{self, Match};
use crate::stages::Stage;
use crate::tournaments::Running;

pub(crate) fn config(stage: &Stage) -> Result<LadderConfig> {
    match stage.config()? {
        StageConfig::Ladder(config) => Ok(config),
        _ => Err(Error::corrupt("étape qui n'est pas un ladder")),
    }
}

fn initial_rating(stage: &Stage) -> Result<i32> {
    i32::try_from(config(stage)?.initial_rating).map_err(Error::corrupt)
}

/// Prépare le groupe et la cote de départ de chaque participant.
pub(crate) async fn open(db: &mut PgConnection, stage: &Stage) -> Result<()> {
    query!(
        "INSERT INTO stage_groups (id, stage_id, kind, number) VALUES ($1, $2, 'ladder', 1)",
        fresh::<GroupId>().0,
        stage.id.0
    )
    .execute(&mut *db)
    .await?;
    query!(
        "INSERT INTO ladder_ratings (stage_id, entry_id, initial_rating, rating)
         SELECT stage_id, entry_id, $2, $2 FROM stage_entries WHERE stage_id = $1 ON CONFLICT DO NOTHING",
        stage.id.0,
        initial_rating(stage)?
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Ajoute un participant en fin de seeds, avec la cote de départ.
pub(crate) async fn join(db: &mut PgConnection, stage: &Stage, entry: EntryId) -> Result<()> {
    query!(
        "INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed)
         SELECT $1::uuid, $2::uuid, $3::uuid, COALESCE(max(seed), 0) + 1 FROM stage_entries WHERE stage_id = $1",
        stage.id.0,
        entry.0,
        stage.tournament_id.0
    )
    .execute(&mut *db)
    .await?;
    query!(
        "INSERT INTO ladder_ratings (stage_id, entry_id, initial_rating, rating) VALUES ($1, $2, $3, $3)",
        stage.id.0,
        entry.0,
        initial_rating(stage)?
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn create_match(
    db: &mut PgConnection,
    _tournament: Running<'_>,
    stage: &Stage,
    best_of: u32,
    entries: [EntryId; 2],
    scheduled_at: Timestamp,
) -> Result<MatchId> {
    let last = query_scalar!("SELECT max(position) FROM matches WHERE stage_id = $1", stage.id.0).fetch_one(&mut *db).await?;
    let position = last.unwrap_or(0) + 1;
    let key = Key::new(bracket::GroupKind::Ladder, 1, position.unsigned_abs());
    let id: MatchId = fresh();
    query!(
        "INSERT INTO matches (id, stage_id, group_id, key, round, position, best_of, state, scheduled_at)
         SELECT $1, $2, g.id, $3, 1, $4, $5, 'ready', $6 FROM stage_groups g WHERE g.stage_id = $2 AND g.kind = 'ladder'",
        id.0,
        stage.id.0,
        key.to_string(),
        position,
        i32::try_from(best_of).map_err(Error::corrupt)?,
        scheduled_at.0
    )
    .execute(&mut *db)
    .await?;
    query!(
        "INSERT INTO match_slots (match_id, stage_id, number, source_type, entry_id)
         SELECT $1, $2, n.number, 'entry', n.id FROM unnest($3::uuid[]) WITH ORDINALITY AS n (id, number)",
        id.0,
        stage.id.0,
        &entries as _
    )
    .execute(db)
    .await?;
    Ok(id)
}

/// Vérifie un résultat sans rien écrire.
pub(crate) fn score(m: &Match, ruleset: &Ruleset, result: &MatchResult) -> Result<Score> {
    if matches!(m.state, MatchState::Pending | MatchState::Cancelled) {
        return Err(EngineError::MatchNotReady.into());
    }
    Ok(Score::of(ruleset.rules(), m.best_of.unsigned_abs(), result, true)?)
}

/// Enregistre un résultat. La première validation donne un numéro, qui fixe pour toujours la place dans le rejeu.
///
/// `automatic` : forfait dû à un retrait.
pub(crate) async fn record(
    db: &mut PgConnection,
    tournament: Running<'_>,
    m: &Match,
    result: &MatchResult,
    at: Option<Timestamp>,
    automatic: bool,
) -> Result<()> {
    #[derive(Serialize)]
    struct Side {
        number: usize,
        score: i64,
        result: SlotResult,
        forfeited: bool,
    }
    let score = score(m, &tournament.ruleset, result)?;
    query!(
        "UPDATE matches SET completed_at = CASE WHEN state = 'completed' THEN completed_at ELSE COALESCE($3::timestamptz, now()) END,
                state = 'completed', outcome = $2, version = version + 1, updated_at = now(),
                validation_no = COALESCE(validation_no, (SELECT COALESCE(max(o.validation_no), 0) + 1 FROM matches o WHERE o.stage_id = matches.stage_id))
         WHERE id = $1",
        m.id.0,
        score.outcome.as_str(),
        at.map(|at| at.0)
    )
    .execute(&mut *db)
    .await?;
    let sides = [0, 1].map(|i| Side {
        number: i + 1,
        score: score.score[i],
        result: match score.winner {
            _ if score.outcome == Outcome::DoubleForfeit => SlotResult::Loss,
            None => SlotResult::Draw,
            Some(winner) if winner == i => SlotResult::Win,
            Some(_) => SlotResult::Loss,
        },
        forfeited: matches!(result, MatchResult::Forfeit(slots) if slots.iter().any(|slot| *slot as usize == i + 1)),
    });
    query!(
        "UPDATE match_slots p SET score = n.score, result = n.result, forfeited = n.forfeited, auto_forfeit = n.forfeited AND $3
         FROM jsonb_to_recordset($2) AS n (number int, score int, result text, forfeited boolean) WHERE p.match_id = $1 AND p.number = n.number",
        m.id.0,
        Json(sides) as _,
        automatic
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Vide une rencontre ; elle garde son numéro de validation, donc sa place dans le rejeu.
pub(crate) async fn reset(db: &mut PgConnection, id: MatchId, state: MatchState) -> Result<()> {
    query!(
        "UPDATE matches SET state = $2, outcome = NULL, started_at = NULL, completed_at = NULL, version = version + 1, updated_at = now()
         WHERE id = $1",
        id.0,
        state.as_str()
    )
    .execute(&mut *db)
    .await?;
    query!(
        "UPDATE match_slots SET score = NULL, result = NULL, forfeited = false, auto_forfeit = false WHERE match_id = $1",
        id.0
    )
    .execute(&mut *db)
    .await?;
    query!("DELETE FROM match_games WHERE match_id = $1", id.0).execute(&mut *db).await?;
    query!("DELETE FROM score_reports WHERE match_id = $1", id.0).execute(db).await?;
    Ok(())
}

/// Ladder relu : ses participants par ordre d'arrivée et toutes ses rencontres rejouées.
struct Loaded {
    ladder: Ladder,
    entries: Vec<EntryId>,
    joined_at: Vec<i64>,
    withdrawn: BTreeSet<Seed>,
}

impl Loaded {
    async fn read(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<Self> {
        let rows = query!(
            r#"SELECT s.entry_id AS "entry: EntryId", s.status AS "status: EntryStatus", r.initial_rating, r.joined_at AS "joined_at: Timestamp"
               FROM stage_entries s JOIN ladder_ratings r USING (stage_id, entry_id) WHERE s.stage_id = $1 ORDER BY s.seed"#,
            stage.id.0
        )
        .fetch_all(&mut *db)
        .await?;
        let entries: Vec<EntryId> = rows.iter().map(|row| row.entry).collect();
        let seeds: HashMap<EntryId, Seed> = entries.iter().copied().zip(Seed::all(entries.len())).collect();
        // `rated = false` : historique importé, hors calcul.
        let mut matches = matches::of_stage(db, stage.id).await?;
        matches.retain(|m| m.state == MatchState::Completed && m.rated);
        matches.sort_by_key(|m| (m.validation_no.is_none(), m.validation_no));
        let duels = matches.iter().map(|m| Ok((m.key, Some(duel(m, &seeds)?)))).collect::<Result<_>>()?;
        let mut ladder =
            Ladder::new(config(stage)?, ruleset.rules(), rows.iter().map(|row| i64::from(row.initial_rating)).collect());
        ladder.load(duels)?;
        let withdrawn = Seed::all(rows.len()).zip(&rows).filter(|(_, row)| row.status == EntryStatus::Withdrawn);
        Ok(Self {
            ladder,
            withdrawn: withdrawn.map(|(seed, _)| seed).collect(),
            joined_at: rows.iter().map(|row| row.joined_at.micros()).collect(),
            entries,
        })
    }

    fn entry(&self, seed: Seed) -> Result<EntryId> {
        self.entries.get(seed.index()).copied().ok_or_else(|| Error::corrupt("seed étranger au ladder"))
    }
}

fn duel(m: &Match, seeds: &HashMap<EntryId, Seed>) -> Result<Duel> {
    let entries: Vec<Seed> = m.slots.iter().filter_map(|slot| seeds.get(&slot.entry.as_ref()?.id).copied()).collect();
    let automatic = || {
        let forfeits = m.slots.iter().filter(|slot| slot.forfeited).map(|slot| slot.number.unsigned_abs());
        MatchResult::Forfeit(forfeits.collect())
    };
    Ok(Duel {
        entries: entries.try_into().map_err(|_| Error::corrupt("rencontre de ladder sans deux participants"))?,
        result: m.result().unwrap_or_else(automatic),
        completed_at: m.completed_at.ok_or_else(|| Error::corrupt("rencontre terminée sans date"))?.micros(),
    })
}

/// Rejoue toutes les rencontres et enregistre les cotes qui changent.
pub(crate) async fn replay(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<()> {
    #[derive(Serialize)]
    struct Rating {
        entry: EntryId,
        rating: i64,
        wins: i64,
        draws: i64,
        losses: i64,
        last_micros: Option<i64>,
    }
    let loaded = Loaded::read(&mut *db, stage, ruleset).await?;
    let rating = |row: LadderRow| {
        let LadderRow { seed, rating, wins, draws, losses, last_played_at } = row;
        Ok(Rating { entry: loaded.entry(seed)?, rating, wins, draws, losses, last_micros: last_played_at })
    };
    let ratings: Vec<Rating> = loaded.ladder.ratings()?.into_iter().map(rating).collect::<Result<_>>()?;
    query!(
        "UPDATE ladder_ratings r SET rating = n.rating, wins = n.wins, draws = n.draws, losses = n.losses, last_played_at = n.last
         FROM (SELECT entry, rating, wins, draws, losses, 'epoch'::timestamptz + last_micros * interval '1 microsecond' AS last
               FROM jsonb_to_recordset($2) AS j (entry uuid, rating int, wins int, draws int, losses int, last_micros bigint)) n
         WHERE r.stage_id = $1 AND r.entry_id = n.entry
           AND (r.rating, r.wins, r.draws, r.losses, r.last_played_at) IS DISTINCT FROM (n.rating, n.wins, n.draws, n.losses, n.last)",
        stage.id.0,
        Json(ratings) as _
    )
    .execute(db)
    .await?;
    Ok(())
}

fn now() -> i64 {
    Timestamp(OffsetDateTime::now_utc()).micros()
}

/// Classement du moment, avec le participant de chaque ligne.
pub(crate) async fn standings(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<(LadderStanding, Vec<EntryId>)> {
    let loaded = Loaded::read(db, stage, ruleset).await?;
    Ok((loaded.ladder.standings(now(), &loaded.joined_at, &loaded.withdrawn)?, loaded.entries))
}

pub(crate) async fn qualifiers(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<Vec<EntryId>> {
    let mut loaded = Loaded::read(db, stage, ruleset).await?;
    loaded.ladder.close();
    let seeds = loaded.ladder.qualifiers(&stage.rule()?, now(), &loaded.joined_at, &loaded.withdrawn)?;
    seeds.into_iter().map(|seed| loaded.entry(seed)).collect()
}
