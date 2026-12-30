use domain::{ConflictCode, GameId, MemberId, PlayerId, Refusal, TeamId, TeamRole, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::error::{Result, found};
use crate::page::{Page, Paging, pattern};
use crate::players::{self, PlayerRef};
use crate::{Locked, fresh, games, nullable};

#[derive(Debug, Serialize)]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    pub tag: String,
    pub country: Option<String>,
    pub owner: Option<PlayerRef>,
    pub archived: bool,
    #[serde(skip)]
    pub sort: String,
}

#[derive(Debug, Serialize)]
pub struct Member {
    pub id: MemberId,
    pub player: PlayerRef,
    pub game_id: Option<GameId>,
    pub role: TeamRole,
    pub active: bool,
    pub joined_at: Timestamp,
}

#[derive(Debug, Deserialize)]
pub struct NewTeam {
    pub name: String,
    pub tag: String,
    pub country: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Change {
    pub name: Option<String>,
    pub tag: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub country: Option<Option<String>>,
    pub owner_player_id: Option<PlayerId>,
}

#[derive(Debug, Deserialize)]
pub struct NewMember {
    pub player_id: PlayerId,
    pub game_id: Option<GameId>,
    pub role: Option<TeamRole>,
}

#[derive(Debug, Deserialize)]
pub struct MemberChange {
    pub role: Option<TeamRole>,
    pub active: Option<bool>,
}

struct TeamRow {
    id: TeamId,
    name: String,
    tag: String,
    country: Option<String>,
    owner_id: Option<PlayerId>,
    owner_handle: Option<String>,
    archived: bool,
    sort: String,
}

impl From<TeamRow> for Team {
    fn from(row: TeamRow) -> Self {
        let owner = row.owner_id.zip(row.owner_handle).map(|(id, handle)| PlayerRef { id, handle });
        let TeamRow { id, name, tag, country, archived, sort, .. } = row;
        Self { id, name, tag, country, owner, archived, sort }
    }
}

struct MemberRow {
    id: MemberId,
    player_id: PlayerId,
    handle: String,
    game_id: Option<GameId>,
    role: TeamRole,
    active: bool,
    joined_at: Timestamp,
}

impl From<MemberRow> for Member {
    fn from(row: MemberRow) -> Self {
        let MemberRow { id, player_id, handle, game_id, role, active, joined_at } = row;
        Self { id, player: PlayerRef { id: player_id, handle }, game_id, role, active, joined_at }
    }
}

macro_rules! select {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(
            TeamRow,
            r#"SELECT t.id AS "id!: _", t.name AS "name!", t.tag AS "tag!", t.country, t.owner_player_id AS "owner_id: _", p.handle AS "owner_handle?",
                      t.archived_at IS NOT NULL AS "archived!", lower(t.name) AS "sort!"
               FROM teams t LEFT JOIN players p ON p.id = t.owner_player_id "# + $tail
            $(, $arg)*
        )
    };
}

macro_rules! select_members {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(
            MemberRow,
            r#"SELECT m.id AS "id: _", m.player_id AS "player_id: _", p.handle, m.game_id AS "game_id: _", m.role AS "role: _",
                      m.active, m.joined_at AS "joined_at: _"
               FROM team_members m JOIN players p ON p.id = m.player_id "# + $tail
            $(, $arg)*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: TeamId) -> Result<Team> {
    Ok(found(select!("WHERE t.id = $1", id.0).fetch_optional(db).await?)?.into())
}

pub async fn list(db: &mut PgConnection, search: Option<&str>, paging: &Paging) -> Result<Page<Team>> {
    let (sort, id) = paging.after::<(String, TeamId)>()?.unzip();
    let rows = select!(
        "WHERE t.archived_at IS NULL AND ($1::text IS NULL OR t.name ILIKE $1)
           AND ($2::text IS NULL OR (lower(t.name), t.id) > ($2, $3::uuid))
         ORDER BY lower(t.name), t.id LIMIT $4",
        pattern(search),
        sort,
        id.map(|id| id.0),
        paging.rows()
    );
    let teams = rows.fetch_all(db).await?.into_iter().map(Team::from).collect();
    paging.page(teams, |team| (team.sort.clone(), team.id))
}

/// Verrouille une équipe avant de la modifier.
pub async fn lock(db: &mut PgConnection, id: TeamId) -> Result<Locked<Team>> {
    Ok(Locked(found(select!("WHERE t.id = $1 FOR UPDATE OF t", id.0).fetch_optional(db).await?)?.into()))
}

impl Team {
    /// Une équipe dissoute n'a plus de propriétaire en droit.
    #[must_use]
    pub fn is_owned_by(&self, player: Option<PlayerId>) -> bool {
        !self.archived && player.is_some() && self.owner.as_ref().map(|owner| owner.id) == player
    }

    pub fn require_live(&self) -> Result<()> {
        if self.archived { Err(ConflictCode::InvalidTransition.because("Cette équipe est dissoute.").into()) } else { Ok(()) }
    }
}

/// Peut agir au nom de l'équipe : son propriétaire ou un capitaine actif (`domain.md`, § 7.3).
pub async fn is_led_by(db: &mut PgConnection, team: TeamId, player: Option<PlayerId>) -> Result<bool> {
    let Some(player) = player else { return Ok(false) };
    let leads = query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM teams t WHERE t.id = $1 AND t.archived_at IS NULL AND (t.owner_player_id = $2 OR EXISTS (
                   SELECT 1 FROM team_members m WHERE m.team_id = t.id AND m.player_id = $2 AND m.role = 'captain' AND m.active))
           ) AS "leads!""#,
        team.0,
        player.0
    );
    Ok(leads.fetch_one(db).await?)
}

/// Crée une équipe ; son propriétaire en est le premier capitaine.
pub async fn create(db: &mut PgConnection, new: &NewTeam, owner: PlayerId) -> Result<TeamId> {
    let id: TeamId = fresh();
    query!(
        "INSERT INTO teams (id, name, tag, country, owner_player_id) VALUES ($1, $2, $3, $4, $5)",
        id.0,
        new.name,
        new.tag,
        new.country,
        owner.0
    )
    .execute(&mut *db)
    .await?;
    query!(
        "INSERT INTO team_members (id, team_id, player_id, role) VALUES ($1, $2, $3, 'captain')",
        fresh::<MemberId>().0,
        id.0,
        owner.0
    )
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn update(db: &mut PgConnection, Locked(team): Locked<Team>, change: Change) -> Result<()> {
    if let Some(owner) = change.owner_player_id
        && !is_active(&mut *db, team.id, owner, None).await?
    {
        return Err(Refusal::field("/owner_player_id", "Le nouveau propriétaire doit être un membre actif.").into());
    }
    query!(
        "UPDATE teams SET name = $2, tag = $3, country = $4, owner_player_id = $5, updated_at = now() WHERE id = $1",
        team.id.0,
        change.name.unwrap_or(team.name),
        change.tag.unwrap_or(team.tag),
        change.country.unwrap_or(team.country),
        change.owner_player_id.or(team.owner.map(|owner| owner.id)).map(|id| id.0)
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn archive(db: &mut PgConnection, team: Locked<Team>) -> Result<()> {
    query!("UPDATE teams SET archived_at = now(), updated_at = now() WHERE id = $1", team.id.0).execute(&mut *db).await?;
    query!("DELETE FROM team_invitations WHERE team_id = $1", team.id.0).execute(db).await?;
    Ok(())
}

pub async fn members(db: &mut PgConnection, team: TeamId) -> Result<Vec<Member>> {
    let rows = select_members!("WHERE m.team_id = $1 ORDER BY m.joined_at, m.id", team.0).fetch_all(db).await?;
    Ok(rows.into_iter().map(Member::from).collect())
}

pub async fn member(db: &mut PgConnection, team: TeamId, id: MemberId) -> Result<Member> {
    Ok(found(select_members!("WHERE m.id = $1 AND m.team_id = $2", id.0, team.0).fetch_optional(db).await?)?.into())
}

/// Vérifie le joueur et le jeu proposés ; `true` si ce joueur a un compte.
pub(crate) async fn check_new(db: &mut PgConnection, new: &NewMember) -> Result<bool> {
    let Some(has_account) = players::has_account(&mut *db, new.player_id).await? else {
        return Err(Refusal::field("/player_id", "Joueur inconnu.").into());
    };
    if let Some(game) = new.game_id {
        games::require(db, game).await?;
    }
    Ok(has_account)
}

/// Ajoute un joueur sans compte, ou celui de la personne connectée : tout autre joueur doit accepter une invitation.
pub async fn add_member(db: &mut PgConnection, team: &Locked<Team>, new: &NewMember, me: Option<PlayerId>) -> Result<MemberId> {
    if check_new(&mut *db, new).await? && me != Some(new.player_id) {
        return Err(ConflictCode::InvitationRequired.because("Ce joueur a un compte : il doit accepter une invitation.").into());
    }
    insert_member(db, team.id, new).await
}

pub(crate) async fn insert_member(db: &mut PgConnection, team: TeamId, new: &NewMember) -> Result<MemberId> {
    let id: MemberId = fresh();
    query!(
        "INSERT INTO team_members (id, team_id, player_id, game_id, role) VALUES ($1, $2, $3, $4, $5)",
        id.0,
        team.0,
        new.player_id.0,
        new.game_id.map(|id| id.0),
        new.role.unwrap_or(TeamRole::Member).as_str()
    )
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn update_member(db: &mut PgConnection, team: &Locked<Team>, member: &Member, change: &MemberChange) -> Result<()> {
    if change.active == Some(false) && is_last_of_owner(&mut *db, team, member).await? {
        return Err(Refusal::field("/active", "Le propriétaire doit rester un membre actif.").into());
    }
    query!(
        "UPDATE team_members SET role = COALESCE($2, role), active = COALESCE($3, active) WHERE id = $1",
        member.id.0,
        change.role.map(TeamRole::as_str),
        change.active
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn remove_member(db: &mut PgConnection, team: &Locked<Team>, member: &Member) -> Result<()> {
    if is_last_of_owner(&mut *db, team, member).await? {
        return Err(ConflictCode::OwnerCannotLeave.into());
    }
    query!("DELETE FROM team_members WHERE id = $1", member.id.0).execute(db).await?;
    Ok(())
}

async fn is_active(db: &mut PgConnection, team: TeamId, player: PlayerId, except: Option<MemberId>) -> Result<bool> {
    let active = query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM team_members WHERE team_id = $1 AND player_id = $2 AND active AND id IS DISTINCT FROM $3) AS "active!""#,
        team.0,
        player.0,
        except.map(|id| id.0)
    );
    Ok(active.fetch_one(db).await?)
}

/// Seule adhésion active du propriétaire : un joueur peut en avoir une par jeu.
async fn is_last_of_owner(db: &mut PgConnection, team: &Team, member: &Member) -> Result<bool> {
    let owns = team.owner.as_ref().is_some_and(|owner| owner.id == member.player.id);
    Ok(owns && !is_active(db, team.id, member.player.id, Some(member.id)).await?)
}

/// Rôle de chaque joueur actif pour ce jeu ; un rôle propre au jeu l'emporte sur le rôle général.
pub(crate) async fn players_for(db: &mut PgConnection, team: TeamId, game: GameId) -> Result<Vec<(PlayerId, TeamRole)>> {
    let rows = query!(
        r#"SELECT player_id AS "player: PlayerId", role AS "role: TeamRole" FROM team_members
           WHERE team_id = $1 AND active AND (game_id IS NULL OR game_id = $2) ORDER BY game_id NULLS FIRST, joined_at, id"#,
        team.0,
        game.0
    )
    .fetch_all(db)
    .await?;
    let mut players: Vec<(PlayerId, TeamRole)> = Vec::new();
    for row in rows {
        match players.iter_mut().find(|(player, _)| *player == row.player) {
            Some((_, role)) => *role = row.role,
            None => players.push((row.player, row.role)),
        }
    }
    Ok(players)
}
