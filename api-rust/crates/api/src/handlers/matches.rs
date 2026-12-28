use domain::{Game, MapId, MatchId, MatchState, StaffRole, Timestamp, TournamentState};
use serde::Deserialize;
use sqlx::PgConnection;
use store::matches::{self, Filter, Match};
use store::tournaments::{self, Tournament};
use store::{Locked, competition, entries};

use crate::call::{Call, Result};
use crate::problem::Problem;
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let mut db = call.db().await?;
    let (_, stage) = super::stages::read(&call, &mut db).await?;
    let query = call.query()?;
    let filter = Filter { state: query.get("state")?, round: query.get("round")?, entry: query.get("entry_id")? };
    let mut db = call.snapshot(&mut db).await?;
    Ok(Reply::ok(matches::list(&mut db, stage.id, &filter, &query.paging()?).await?))
}

async fn read(call: &Call, db: &mut PgConnection) -> Result<Tournament> {
    let tournament = matches::tournament_of(db, call.id("match_id")?).await?;
    Ok(tournaments::read(db, call.identity(), tournament).await?)
}

async fn view(db: &mut PgConnection, id: MatchId) -> Result {
    let m = matches::get(db, id).await?;
    let version = m.version;
    Reply::ok(m).version(version)
}

/// Verrouille le tournoi de la rencontre du chemin.
async fn lock(call: &Call, db: &mut PgConnection) -> Result<(Locked<Tournament>, Match)> {
    let id: MatchId = call.id("match_id")?;
    let tournament = matches::tournament_of(db, id).await?;
    let tournament = tournaments::lock(db, Some(call.me()?), tournament).await?;
    let m = matches::get(db, id).await?;
    // Les droits passent avant l'état : un tiers n'apprend rien du tournoi.
    if tournament.state != TournamentState::InProgress {
        tournament.require(StaffRole::Referee)?;
    }
    Ok((tournament, m))
}

pub async fn get(call: Call) -> Result {
    let mut db = call.db().await?;
    read(&call, &mut db).await?;
    view(&mut *call.snapshot(&mut db).await?, call.id("match_id")?).await
}

#[derive(Deserialize)]
struct Schedule {
    scheduled_at: Option<Timestamp>,
}

pub async fn schedule(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, m) = lock(&call, &mut tx).await?;
    tournament.running()?;
    tournament.require(StaffRole::Referee)?;
    let Schedule { scheduled_at } = call.body()?;
    call.check_version(m.version)?;
    matches::schedule(&mut tx, &m, scheduled_at).await?;
    let reply = view(&mut tx, m.id).await?;
    tx.commit().await?;
    Ok(reply)
}

/// Un ladder vit sans arbitre : ses joueurs lancent eux-mêmes leurs rencontres.
pub async fn start(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, m) = lock(&call, &mut tx).await?;
    let running = tournament.running()?;
    if !m.is_ladder() || entries::slot_of(&mut tx, m.id, call.identity()).await?.is_none() {
        tournament.require(StaffRole::Referee)?;
    }
    competition::start(&mut tx, running, &m).await?;
    let reply = view(&mut tx, m.id).await?;
    tx.commit().await?;
    Ok(reply)
}

/// Corriger une rencontre terminée demande un motif.
fn check_reason(m: &Match, reason: Option<&str>) -> Result<()> {
    if m.state == MatchState::Completed && reason.is_none() {
        return Err(Problem::field("/reason", "Motif obligatoire pour une rencontre terminée."));
    }
    Ok(())
}

/// Garde la trace de la correction d'une rencontre terminée, puis la rend.
async fn corrected(call: &Call, db: &mut PgConnection, before: &Match, reason: Option<&str>) -> Result {
    if let Some(reason) = reason.filter(|_| before.state == MatchState::Completed) {
        competition::log_correction(db, before, call.me()?.account, reason).await?;
    }
    view(db, before.id).await
}

#[derive(Deserialize)]
struct Transition {
    to: MatchState,
    reason: Option<String>,
}

pub async fn transition(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, m) = lock(&call, &mut tx).await?;
    let running = tournament.running()?;
    tournament.require(StaffRole::Referee)?;
    let Transition { to, reason } = call.body()?;
    call.check_version(m.version)?;
    check_reason(&m, reason.as_deref())?;
    match to {
        MatchState::Ready => competition::reset(&mut tx, running, &m).await?,
        _ => competition::cancel(&mut tx, running, &m).await?,
    }
    let reply = corrected(&call, &mut tx, &m, reason.as_deref()).await?;
    tx.commit().await?;
    Ok(reply)
}

pub async fn reports(call: Call) -> Result {
    let id: MatchId = call.id("match_id")?;
    let mut db = call.db().await?;
    let tournament = read(&call, &mut db).await?;
    if !tournament.grants(StaffRole::Referee) && entries::slot_of(&mut db, id, call.identity()).await?.is_none() {
        return Err(Problem::forbidden());
    }
    Ok(Reply::items(competition::reports(&mut db, id).await?))
}

pub async fn report(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, m) = lock(&call, &mut tx).await?;
    let running = tournament.running()?;
    let slot = entries::slot_of(&mut tx, m.id, call.identity()).await?.ok_or_else(Problem::forbidden)?;
    let input = call.body()?;
    competition::report(&mut tx, running, &m, slot, call.me()?.account, &input).await?;
    let reply = view(&mut tx, m.id).await?;
    tx.commit().await?;
    Ok(reply)
}

/// Les manches jouées, ou les places forfaites.
#[derive(Deserialize)]
struct ResultInput {
    games: Option<Vec<Game>>,
    #[serde(default)]
    forfeits: Vec<u32>,
    reason: Option<String>,
}

pub async fn set_result(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, m) = lock(&call, &mut tx).await?;
    let running = tournament.running()?;
    tournament.require(StaffRole::Referee)?;
    let ResultInput { games, forfeits, reason } = call.body()?;
    call.check_version(m.version)?;
    check_reason(&m, reason.as_deref())?;
    competition::set_result(&mut tx, running, &m, games.as_deref(), forfeits).await?;
    let reply = corrected(&call, &mut tx, &m, reason.as_deref()).await?;
    tx.commit().await?;
    Ok(reply)
}

#[derive(Deserialize)]
struct VetoInput {
    map_id: MapId,
}

pub async fn veto(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, m) = lock(&call, &mut tx).await?;
    let running = tournament.running()?;
    let slot = entries::slot_of(&mut tx, m.id, call.identity()).await?.ok_or_else(Problem::forbidden)?;
    let VetoInput { map_id } = call.body()?;
    competition::veto(&mut tx, running, &m, slot, map_id).await?;
    let reply = view(&mut tx, m.id).await?;
    tx.commit().await?;
    Ok(reply)
}
