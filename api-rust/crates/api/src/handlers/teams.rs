use domain::{GlobalRole, MemberId, TeamId};
use sqlx::PgConnection;
use store::Locked;
use store::teams::{self, Team};

use crate::call::{Call, Result};
use crate::problem::Problem;
use crate::reply::Reply;

pub async fn list(call: Call) -> Result {
    let query = call.query()?;
    Ok(Reply::ok(teams::list(&mut *call.db().await?, query.search(), &query.paging()?).await?))
}

pub async fn get(call: Call) -> Result {
    let id = call.id("team_id")?;
    Ok(Reply::ok(teams::get(&mut *call.db().await?, id).await?))
}

pub async fn create(call: Call) -> Result {
    let owner = call.me()?.player.ok_or_else(Problem::forbidden)?;
    let input = call.body()?;
    let mut tx = call.begin().await?;
    let id = teams::create(&mut tx, &input, owner).await?;
    let team = teams::get(&mut tx, id).await?;
    tx.commit().await?;
    Reply::ok(team).created().at("teams", id)
}

/// Équipe dont la personne est propriétaire, ou que modère un `community_manager`.
async fn owned(call: &Call, db: &mut PgConnection) -> Result<Locked<Team>> {
    let team = teams::lock(db, call.id("team_id")?).await?;
    if !call.has_role(GlobalRole::CommunityManager) && !team.is_owned_by(call.me()?.player) {
        return Err(Problem::forbidden());
    }
    team.require_live()?;
    Ok(team)
}

/// La personne peut-elle gérer les membres : propriétaire, capitaine ou `community_manager`.
pub(super) async fn require_leader(call: &Call, db: &mut PgConnection, team: &Locked<Team>) -> Result<()> {
    if !call.has_role(GlobalRole::CommunityManager) && !teams::is_led_by(db, team.id, call.me()?.player).await? {
        return Err(Problem::forbidden());
    }
    Ok(team.require_live()?)
}

pub async fn update(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let team = owned(&call, &mut tx).await?;
    let id: TeamId = team.id;
    teams::update(&mut tx, team, call.body()?).await?;
    let team = teams::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(team))
}

pub async fn archive(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let team = owned(&call, &mut tx).await?;
    teams::archive(&mut tx, team).await?;
    tx.commit().await?;
    Ok(Reply::none())
}

pub async fn members(call: Call) -> Result {
    let mut db = call.db().await?;
    let team = teams::get(&mut db, call.id("team_id")?).await?;
    Ok(Reply::items(teams::members(&mut db, team.id).await?))
}

pub async fn add_member(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let team = teams::lock(&mut tx, call.id("team_id")?).await?;
    require_leader(&call, &mut tx, &team).await?;
    let id = teams::add_member(&mut tx, &team, &call.body()?, call.me()?.player).await?;
    let member = teams::member(&mut tx, team.id, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(member).created())
}

pub async fn update_member(call: Call) -> Result {
    let id: MemberId = call.id("member_id")?;
    let mut tx = call.begin().await?;
    let team = teams::lock(&mut tx, call.id("team_id")?).await?;
    require_leader(&call, &mut tx, &team).await?;
    let member = teams::member(&mut tx, team.id, id).await?;
    teams::update_member(&mut tx, &team, &member, &call.body()?).await?;
    let member = teams::member(&mut tx, team.id, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(member))
}

/// Chacun peut quitter une équipe de lui-même.
pub async fn remove_member(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let team = teams::lock(&mut tx, call.id("team_id")?).await?;
    let member = teams::member(&mut tx, team.id, call.id("member_id")?).await?;
    if call.me()?.player != Some(member.player.id) {
        require_leader(&call, &mut tx, &team).await?;
    }
    teams::remove_member(&mut tx, &team, &member).await?;
    tx.commit().await?;
    Ok(Reply::none())
}
