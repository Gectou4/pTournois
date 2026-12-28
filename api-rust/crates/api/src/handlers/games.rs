use domain::{GameId, GlobalRole};
use store::games;

use crate::call::{Call, Result};
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let query = call.query()?;
    Ok(Reply::ok(games::list(&mut *call.db().await?, query.search(), &query.paging()?).await?))
}

pub async fn get(call: Call) -> Result {
    let id = call.id("game_id")?;
    Ok(Reply::ok(games::get(&mut *call.db().await?, id).await?))
}

pub async fn create(call: Call) -> Result {
    call.require_role(GlobalRole::Admin)?;
    let input = call.body()?;
    let mut tx = call.begin().await?;
    let id = games::create(&mut tx, &input).await?;
    let game = games::get(&mut tx, id).await?;
    tx.commit().await?;
    Reply::ok(game).created().at("games", id)
}

pub async fn replace(call: Call) -> Result {
    call.require_role(GlobalRole::Admin)?;
    let id: GameId = call.id("game_id")?;
    let mut tx = call.begin().await?;
    games::lock(&mut tx, id).await?;
    games::replace(&mut tx, id, &call.body()?).await?;
    let game = games::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(game))
}
