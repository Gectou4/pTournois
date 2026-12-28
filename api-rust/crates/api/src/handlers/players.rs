use domain::{GlobalRole, PlayerId};
use store::players;

use crate::call::{Call, Result};
use crate::problem::Problem;
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let query = call.query()?;
    Ok(Reply::ok(players::list(&mut *call.db().await?, query.search(), &query.paging()?).await?))
}

pub async fn get(call: Call) -> Result {
    let id = call.id("player_id")?;
    Ok(Reply::ok(players::get(&mut *call.db().await?, id).await?))
}

/// Joueur invité, sans compte.
pub async fn create(call: Call) -> Result {
    if !call.has_role(GlobalRole::TournamentAdmin) && !call.has_role(GlobalRole::CommunityManager) {
        return Err(Problem::forbidden());
    }
    let mut tx = call.begin().await?;
    let id = players::create(&mut tx, &call.body()?).await?;
    let player = players::get(&mut tx, id).await?;
    tx.commit().await?;
    Reply::ok(player).created().at("players", id)
}

pub async fn update(call: Call) -> Result {
    let id: PlayerId = call.id("player_id")?;
    let mut tx = call.begin().await?;
    let player = players::lock(&mut tx, id).await?;
    if call.me()?.player != Some(id) {
        call.require_role(GlobalRole::CommunityManager)?;
    }
    players::update(&mut tx, player, call.body()?).await?;
    let player = players::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(player))
}
