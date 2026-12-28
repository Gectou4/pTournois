use domain::{StaffRole, StageId, StageSpec, StageState};
use serde::Deserialize;
use sqlx::PgConnection;
use store::stages::{self, Stage};
use store::tournaments::{self, Tournament};
use store::{Locked, competition, matches, standings};

use crate::call::{Call, Result};
use crate::reply::Reply;

/// Lit l'étape du chemin, si son tournoi est visible.
pub async fn read(call: &Call, db: &mut PgConnection) -> Result<(Tournament, Stage)> {
    let id: StageId = call.id("stage_id")?;
    let tournament = stages::tournament_of(db, id).await?;
    let tournament = tournaments::read(db, call.identity(), tournament).await?;
    Ok((tournament, stages::get(db, id).await?))
}

/// Verrouille le tournoi de l'étape du chemin, pour un organisateur.
async fn lock(call: &Call, db: &mut PgConnection) -> Result<(Locked<Tournament>, Stage)> {
    let id: StageId = call.id("stage_id")?;
    let tournament = stages::tournament_of(db, id).await?;
    let tournament = tournaments::lock(db, Some(call.me()?), tournament).await?;
    tournament.require(StaffRole::Organizer)?;
    Ok((tournament, stages::get(db, id).await?))
}

async fn view(db: &mut PgConnection, id: StageId) -> Result {
    let stage = stages::view(db, id).await?;
    let version = stage.version;
    Reply::ok(stage).version(version)
}

pub async fn create(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let tournament = super::tournaments::lock(&call, &mut tx, StaffRole::Organizer).await?;
    let id = stages::create(&mut tx, tournament.not_started()?, &call.body()?).await?;
    let reply = view(&mut tx, id).await?;
    tx.commit().await?;
    reply.created().at("stages", id)
}

pub async fn get(call: Call) -> Result {
    let mut db = call.db().await?;
    let (_, stage) = read(&call, &mut db).await?;
    view(&mut db, stage.id).await
}

pub async fn replace(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, stage) = lock(&call, &mut tx).await?;
    let spec: StageSpec = call.body()?;
    call.check_version(stage.version)?;
    stages::replace(&mut tx, &tournament, &stage, spec).await?;
    let reply = view(&mut tx, stage.id).await?;
    tx.commit().await?;
    Ok(reply)
}

pub async fn delete(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, stage) = lock(&call, &mut tx).await?;
    stages::delete(&mut tx, tournament.not_started()?, &stage).await?;
    tx.commit().await?;
    Ok(Reply::none())
}

#[derive(Deserialize)]
struct Transition {
    to: StageState,
}

pub async fn transition(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, stage) = lock(&call, &mut tx).await?;
    let running = tournament.running()?;
    let Transition { to } = call.body()?;
    competition::transition(&mut tx, running, &stage, to).await?;
    let reply = view(&mut tx, stage.id).await?;
    tx.commit().await?;
    Ok(reply)
}

pub async fn seeds(call: Call) -> Result {
    let mut db = call.db().await?;
    let (_, stage) = read(&call, &mut db).await?;
    Ok(Reply::items(stages::seeds(&mut db, stage.id).await?))
}

pub async fn set_seeds(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, stage) = lock(&call, &mut tx).await?;
    stages::reorder(&mut tx, &tournament, &stage, call.body()?).await?;
    let seeds = stages::seeds(&mut tx, stage.id).await?;
    tx.commit().await?;
    Ok(Reply::items(seeds))
}

pub async fn generate_round(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, stage) = lock(&call, &mut tx).await?;
    let round = competition::next_round(&mut tx, tournament.running()?, &stage).await?;
    let created = matches::of_round(&mut tx, stage.id, round).await?;
    tx.commit().await?;
    Ok(Reply::items(created).created())
}

pub async fn cancel_round(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, stage) = lock(&call, &mut tx).await?;
    competition::cancel_round(&mut tx, tournament.running()?, &stage, call.round()?).await?;
    tx.commit().await?;
    Ok(Reply::none())
}

pub async fn standings(call: Call) -> Result {
    let mut db = call.db().await?;
    let (tournament, stage) = read(&call, &mut db).await?;
    let mut db = call.snapshot(&mut db).await?;
    // Relue : un résultat a pu la faire avancer depuis.
    let stage = stages::get(&mut db, stage.id).await?;
    Ok(Reply::ok(standings::view(&mut db, &stage, &tournament.ruleset).await?))
}
