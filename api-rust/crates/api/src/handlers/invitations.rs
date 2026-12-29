use domain::{GlobalRole, TeamId};
use sqlx::PgConnection;
use store::{invitations, teams};

use super::teams::require_leader;
use crate::call::{Call, Result};
use crate::problem::Problem;
use crate::reply::Reply;

/// La personne gère-t-elle cette équipe ou la modère-t-elle ?
async fn runs(call: &Call, db: &mut PgConnection, team: TeamId) -> Result<bool> {
    Ok(call.has_role(GlobalRole::CommunityManager) || teams::is_led_by(db, team, call.me()?.player).await?)
}

pub async fn of_team(call: Call) -> Result {
    let mut db = call.db().await?;
    let team = teams::get(&mut db, call.id("team_id")?).await?;
    if !runs(&call, &mut db, team.id).await? {
        return Err(Problem::forbidden());
    }
    Ok(Reply::items(invitations::of_team(&mut db, team.id).await?))
}

pub async fn mine(call: Call) -> Result {
    let received = match call.me()?.player {
        Some(player) => invitations::of_player(&mut *call.db().await?, player).await?,
        None => Vec::new(),
    };
    Ok(Reply::items(received))
}

pub async fn create(call: Call) -> Result {
    let mut tx = call.begin().await?;
    let team = teams::lock(&mut tx, call.id("team_id")?).await?;
    require_leader(&call, &mut tx, &team).await?;
    let id = invitations::create(&mut tx, &team, &call.body()?).await?;
    let invitation = invitations::get(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(invitation).created())
}

/// Le joueur refuse, ou l'équipe annule. Pour les autres, l'invitation n'existe pas.
pub async fn delete(call: Call) -> Result {
    let mut db = call.db().await?;
    let invitation = invitations::get(&mut db, call.id("invitation_id")?).await?;
    if call.me()?.player != Some(invitation.player.id) && !runs(&call, &mut db, invitation.team.id).await? {
        return Err(Problem::not_found());
    }
    invitations::delete(&mut db, invitation.id).await?;
    Ok(Reply::none())
}

pub async fn accept(call: Call) -> Result {
    let player = call.me()?.player.ok_or_else(Problem::not_found)?;
    let mut tx = call.begin().await?;
    let invitation = invitations::get(&mut tx, call.id("invitation_id")?).await?;
    let team = teams::lock(&mut tx, invitation.team.id).await?;
    let id = invitations::accept(&mut tx, &team, invitation.id, player).await?;
    let member = teams::member(&mut tx, team.id, id).await?;
    tx.commit().await?;
    Ok(Reply::ok(member))
}
