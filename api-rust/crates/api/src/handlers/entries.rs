use domain::{EntryId, EntryState, StaffRole, TournamentId};
use serde::Deserialize;
use sqlx::PgConnection;
use store::Locked;
use store::entries::{self, Entry, MemberInput};
use store::tournaments::{self, Tournament};

use crate::call::{Call, Result};
use crate::problem::Problem;
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let mut db = call.db().await?;
    let tournament = tournaments::read(&mut db, call.identity(), call.id("tournament_id")?).await?;
    let query = call.query()?;
    Ok(Reply::ok(entries::list(&mut db, tournament.id, query.get("state")?, &query.paging()?).await?))
}

pub async fn create(call: Call) -> Result {
    let tournament: TournamentId = call.id("tournament_id")?;
    let mut tx = call.begin().await?;
    let tournament = tournaments::lock(&mut tx, Some(call.me()?), tournament).await?;
    let id = entries::register(&mut tx, &tournament, call.me()?, &call.body()?).await?;
    let entry = entries::get(&mut tx, id).await?;
    tx.commit().await?;
    Reply::ok(entry).created().at("entries", id)
}

pub async fn set_seeds(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let tournament = super::tournaments::lock(&call, &mut tx, StaffRole::Organizer).await?;
    entries::set_seeds(&mut tx, tournament.not_started()?, call.body()?).await?;
    let seeds = entries::seeds(&mut tx, tournament.id).await?;
    tx.commit().await?;
    Ok(Reply::items(seeds))
}

pub async fn get(call: Call) -> Result {
    let id: EntryId = call.id("entry_id")?;
    let mut db = call.db().await?;
    let tournament = entries::tournament_of(&mut db, id).await?;
    tournaments::read(&mut db, call.identity(), tournament).await?;
    Ok(Reply::ok(entries::get(&mut db, id).await?))
}

/// Verrouille le tournoi du participant du chemin.
async fn lock(call: &Call, db: &mut PgConnection) -> Result<(Locked<Tournament>, Entry)> {
    let id: EntryId = call.id("entry_id")?;
    let tournament = entries::tournament_of(db, id).await?;
    let tournament = tournaments::lock(db, Some(call.me()?), tournament).await?;
    Ok((tournament, entries::get(db, id).await?))
}

#[derive(Deserialize)]
struct RosterInput {
    members: Vec<MemberInput>,
}

pub async fn set_roster(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, entry) = lock(&call, &mut tx).await?;
    if !tournament.grants(StaffRole::Organizer) && !entries::is_controlled_by(&mut tx, entry.id, call.me()?).await? {
        return Err(Problem::forbidden());
    }
    entries::require_open_roster(&tournament, &entry)?;
    let RosterInput { members } = call.body()?;
    entries::set_roster(&mut tx, &tournament, &entry, &members).await?;
    let entry = entries::get(&mut tx, entry.id).await?;
    tx.commit().await?;
    Ok(Reply::ok(entry))
}

#[derive(Deserialize)]
struct Transition {
    to: EntryState,
    reason: Option<String>,
}

/// Un participant se pointe ou se retire lui-même ; le reste revient à un organisateur.
pub async fn transition(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let (tournament, entry) = lock(&call, &mut tx).await?;
    let Transition { to, reason } = call.body()?;
    let is_own = matches!(to, EntryState::CheckedIn | EntryState::Withdrawn)
        && entries::is_controlled_by(&mut tx, entry.id, call.me()?).await?;
    if !is_own && !tournament.grants(StaffRole::Organizer) {
        return Err(Problem::forbidden());
    }
    entries::transition(&mut tx, &tournament, &entry, to, reason.as_deref()).await?;
    let entry = entries::get(&mut tx, entry.id).await?;
    tx.commit().await?;
    Ok(Reply::ok(entry))
}
