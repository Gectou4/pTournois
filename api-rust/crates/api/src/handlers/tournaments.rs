use domain::{AccountId, GameId, StaffRole, TournamentId, TournamentState};
use serde::Deserialize;
use sqlx::PgConnection;
use store::Locked;
use store::tournaments::{self, Change, Filter, Tournament};

use crate::call::{Call, Result};
use crate::reply::Reply;

/// Verrouille le tournoi du chemin pour qui y a au moins ce rôle.
pub async fn lock(call: &Call, db: &mut PgConnection, role: StaffRole) -> Result<Locked<Tournament>> {
    let tournament = tournaments::lock(db, Some(call.me()?), call.id("tournament_id")?).await?;
    tournament.require(role)?;
    Ok(tournament)
}

async fn detail(db: &mut PgConnection, id: TournamentId) -> Result {
    let tournament = tournaments::detail(db, id).await?;
    let version = tournament.summary.version;
    Reply::ok(tournament).version(version)
}

pub async fn list(call: Call) -> Result {
    let query = call.query()?;
    let game: Option<GameId> = query.get("game_id")?;
    let filter = Filter { search: query.search(), state: query.get("state")?, game };
    Ok(Reply::ok(tournaments::list(&mut *call.db().await?, call.identity(), filter, &query.paging()?).await?))
}

pub async fn create(call: Call) -> Result {
    let owner = call.me()?.account;
    let input = call.body()?;
    let mut tx = call.begin().await?;
    let id = tournaments::create(&mut tx, owner, input).await?;
    let reply = detail(&mut tx, id).await?;
    tx.commit().await?;
    reply.created().at("tournaments", id)
}

pub async fn get(call: Call) -> Result {
    let mut db = call.db().await?;
    let tournament = tournaments::read(&mut db, call.identity(), call.id("tournament_id")?).await?;
    detail(&mut *call.snapshot(&mut db).await?, tournament.id).await
}

pub async fn update(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let tournament = lock(&call, &mut tx, StaffRole::Organizer).await?;
    let change: Change = call.body()?;
    call.check_version(tournament.version)?;
    if change.ruleset.is_some() && !tournament.state.has_started() {
        // Retirer un réglage obligatoire se voit seulement une fois la modification appliquée.
        call.app.contract.check_ruleset(&tournament.merged_ruleset(&change))?;
    }
    tournaments::update(&mut tx, &tournament, change).await?;
    let reply = detail(&mut tx, tournament.id).await?;
    tx.commit().await?;
    Ok(reply)
}

pub async fn delete(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let tournament = lock(&call, &mut tx, StaffRole::Owner).await?;
    tournaments::delete(&mut tx, &tournament).await?;
    tx.commit().await?;
    Ok(Reply::none())
}

#[derive(Deserialize)]
struct Transition {
    to: TournamentState,
    reason: Option<String>,
}

pub async fn transition(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let tournament = lock(&call, &mut tx, StaffRole::Organizer).await?;
    let id = tournament.id;
    let Transition { to, reason } = call.body()?;
    tournaments::transition(&mut tx, tournament, to, reason.as_deref()).await?;
    let reply = detail(&mut tx, id).await?;
    tx.commit().await?;
    Ok(reply)
}

pub async fn staff(call: Call) -> Result {
    let mut db = call.db().await?;
    let tournament = tournaments::read(&mut db, call.identity(), call.id("tournament_id")?).await?;
    tournament.require(StaffRole::Referee)?;
    Ok(Reply::items(tournaments::staff(&mut db, tournament.id).await?))
}

#[derive(Deserialize)]
struct StaffInput {
    role: StaffRole,
}

pub async fn set_staff(call: Call) -> Result {
    let account: AccountId = call.id("account_id")?;
    let mut tx = call.begin().await?;
    let tournament = lock(&call, &mut tx, StaffRole::Owner).await?;
    let StaffInput { role } = call.body()?;
    let member = tournaments::set_staff(&mut tx, &tournament, account, role).await?;
    tx.commit().await?;
    Ok(Reply::ok(member))
}

/// Chacun peut renoncer à son propre rôle.
pub async fn remove_staff(call: Call) -> Result {
    let account: AccountId = call.id("account_id")?;
    let needed = if call.me()?.account == account { StaffRole::Referee } else { StaffRole::Owner };
    let mut tx = call.begin().await?;
    let tournament = lock(&call, &mut tx, needed).await?;
    tournaments::remove_staff(&mut tx, &tournament, account).await?;
    tx.commit().await?;
    Ok(Reply::none())
}
