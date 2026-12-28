use domain::{ChallengeId, StageId};
use store::{challenges, stages, tournaments};

use crate::call::{Call, Result};
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let mut db = call.db().await?;
    let (_, stage) = super::stages::read(&call, &mut db).await?;
    let query = call.query()?;
    Ok(Reply::ok(challenges::list(&mut db, stage.id, query.get("state")?, query.get("entry_id")?, &query.paging()?).await?))
}

pub async fn get(call: Call) -> Result {
    let id: ChallengeId = call.id("challenge_id")?;
    let mut db = call.db().await?;
    let tournament = challenges::tournament_of(&mut db, id).await?;
    tournaments::read(&mut db, call.identity(), tournament).await?;
    Ok(Reply::ok(challenges::get(&mut db, id).await?))
}

pub async fn create(call: Call) -> Result {
    let stage: StageId = call.id("stage_id")?;
    let mut tx = call.begin().await?;
    let tournament = stages::tournament_of(&mut tx, stage).await?;
    let tournament = tournaments::lock(&mut tx, Some(call.me()?), tournament).await?;
    let stage = stages::get(&mut tx, stage).await?;
    challenges::require_ladder(&stage)?;
    let id = challenges::create(&mut tx, &tournament, &stage, call.me()?, &call.body()?).await?;
    let challenge = challenges::get(&mut tx, id).await?;
    tx.commit().await?;
    Reply::ok(challenge).created().at("challenges", id)
}

pub async fn respond(call: Call) -> Result {
    let id: ChallengeId = call.id("challenge_id")?;
    let mut tx = call.begin().await?;
    let tournament = challenges::tournament_of(&mut tx, id).await?;
    let tournament = tournaments::lock(&mut tx, Some(call.me()?), tournament).await?;
    let challenge = challenges::get(&mut tx, id).await?;
    challenges::respond(&mut tx, &tournament, &challenge, call.me()?, &call.body()?).await?;
    let challenge = challenges::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(challenge))
}
