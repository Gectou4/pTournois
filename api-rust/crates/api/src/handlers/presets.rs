use domain::{GlobalRole, PresetId};
use store::presets;

use crate::call::{Call, Result};
use crate::problem::Problem;
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let game = call.query()?.get("game_id")?;
    Ok(Reply::items(presets::list(&mut *call.db().await?, game).await?))
}

pub async fn get(call: Call) -> Result {
    let id = call.id("preset_id")?;
    Ok(Reply::ok(presets::get(&mut *call.db().await?, id).await?))
}

pub async fn create(call: Call) -> Result {
    call.require_role(GlobalRole::Admin)?;
    let input = call.body()?;
    let mut tx = call.begin().await?;
    let id = presets::create(&mut tx, &input).await?;
    let preset = presets::get(&mut tx, id).await?;
    tx.commit().await?;
    Reply::ok(preset).created().at("presets", id)
}

pub async fn replace(call: Call) -> Result {
    call.require_role(GlobalRole::Admin)?;
    let id: PresetId = call.id("preset_id")?;
    let mut tx = call.begin().await?;
    presets::get(&mut tx, id).await?;
    presets::replace(&mut tx, id, &call.body()?).await?;
    let preset = presets::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(preset))
}

pub async fn delete(call: Call) -> Result {
    call.require_role(GlobalRole::Admin)?;
    let id = call.id("preset_id")?;
    if presets::delete(&mut *call.db().await?, id).await? { Ok(Reply::none()) } else { Err(Problem::not_found()) }
}
