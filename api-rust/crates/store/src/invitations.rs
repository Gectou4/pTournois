use domain::{ConflictCode, GameId, InvitationId, MemberId, PlayerId, Refusal, TeamId, TeamRole, Timestamp};
use serde::Serialize;
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::error::{Result, found};
use crate::players::PlayerRef;
use crate::teams::{self, NewMember, Team};
use crate::{Locked, fresh};

/// Proposition d'entrer dans une équipe ; elle disparaît une fois acceptée, refusée ou annulée.
#[derive(Debug, Serialize)]
pub struct Invitation {
    pub id: InvitationId,
    pub team: Team,
    pub player: PlayerRef,
    pub game_id: Option<GameId>,
    pub role: TeamRole,
    pub created_at: Timestamp,
}

struct Row {
    id: InvitationId,
    player_id: PlayerId,
    handle: String,
    game_id: Option<GameId>,
    role: TeamRole,
    created_at: Timestamp,
    team_id: TeamId,
    name: String,
    tag: String,
    country: Option<String>,
    owner_id: Option<PlayerId>,
    owner_handle: Option<String>,
    archived: bool,
}

impl From<Row> for Invitation {
    fn from(row: Row) -> Self {
        let owner = row.owner_id.zip(row.owner_handle).map(|(id, handle)| PlayerRef { id, handle });
        let sort = row.name.to_lowercase();
        let Row { id, game_id, role, created_at, team_id, name, tag, country, archived, .. } = row;
        let team = Team { id: team_id, name, tag, country, owner, archived, sort };
        Self { id, team, player: PlayerRef { id: row.player_id, handle: row.handle }, game_id, role, created_at }
    }
}

macro_rules! select {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(
            Row,
            r#"SELECT i.id AS "id!: _", i.player_id AS "player_id!: _", p.handle AS "handle!", i.game_id AS "game_id: _", i.role AS "role!: _",
                      i.created_at AS "created_at!: _", t.id AS "team_id!: _", t.name AS "name!", t.tag AS "tag!", t.country,
                      t.owner_player_id AS "owner_id: _", o.handle AS "owner_handle?", t.archived_at IS NOT NULL AS "archived!"
               FROM team_invitations i JOIN players p ON p.id = i.player_id JOIN teams t ON t.id = i.team_id
               LEFT JOIN players o ON o.id = t.owner_player_id "# + $tail
            $(, $arg)*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: InvitationId) -> Result<Invitation> {
    Ok(found(select!("WHERE i.id = $1", id.0).fetch_optional(db).await?)?.into())
}

pub async fn of_team(db: &mut PgConnection, team: TeamId) -> Result<Vec<Invitation>> {
    let rows = select!("WHERE i.team_id = $1 ORDER BY i.created_at, i.id", team.0).fetch_all(db).await?;
    Ok(rows.into_iter().map(Invitation::from).collect())
}

pub async fn of_player(db: &mut PgConnection, player: PlayerId) -> Result<Vec<Invitation>> {
    let rows = select!("WHERE i.player_id = $1 ORDER BY i.created_at, i.id", player.0).fetch_all(db).await?;
    Ok(rows.into_iter().map(Invitation::from).collect())
}

pub async fn create(db: &mut PgConnection, team: &Locked<Team>, new: &NewMember) -> Result<InvitationId> {
    if !teams::check_new(&mut *db, new).await? {
        return Err(Refusal::field("/player_id", "Ce joueur n'a pas de compte : il s'ajoute directement.").into());
    }
    let game = new.game_id.map(|id| id.0);
    let is_member = query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM team_members WHERE team_id = $1 AND player_id = $2 AND game_id IS NOT DISTINCT FROM $3) AS "is_member!""#,
        team.id.0,
        new.player_id.0,
        game
    );
    if is_member.fetch_one(&mut *db).await? {
        return Err(ConflictCode::AlreadyExists.because("Ce joueur est déjà membre.").into());
    }
    let id: InvitationId = fresh();
    query!(
        "INSERT INTO team_invitations (id, team_id, player_id, game_id, role) VALUES ($1, $2, $3, $4, $5)",
        id.0,
        team.id.0,
        new.player_id.0,
        game,
        new.role.unwrap_or(TeamRole::Member).as_str()
    )
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn delete(db: &mut PgConnection, id: InvitationId) -> Result<()> {
    query!("DELETE FROM team_invitations WHERE id = $1", id.0).execute(db).await?;
    Ok(())
}

/// Fait du joueur invité un membre. L'équipe est déjà verrouillée, comme pour toute écriture sur ses membres :
/// l'invitation a pu disparaître entre-temps.
pub async fn accept(db: &mut PgConnection, team: &Locked<Team>, id: InvitationId, player: PlayerId) -> Result<MemberId> {
    let taken = query!(
        r#"DELETE FROM team_invitations WHERE id = $1 AND team_id = $2 AND player_id = $3
           RETURNING game_id AS "game_id: GameId", role AS "role: TeamRole""#,
        id.0,
        team.id.0,
        player.0
    );
    let taken = found(taken.fetch_optional(&mut *db).await?)?;
    let new = NewMember { player_id: player, game_id: taken.game_id, role: Some(taken.role) };
    teams::insert_member(db, team.id, &new).await
}
