use std::collections::BTreeMap;

use domain::{AccountId, PlayerId};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::error::{Result, found};
use crate::page::{Page, Paging, pattern};
use crate::{Locked, fresh, nullable};

type GameAccounts = BTreeMap<String, String>;

#[derive(Clone, Debug, Serialize)]
pub struct Player {
    pub id: PlayerId,
    pub handle: String,
    pub country: Option<String>,
    pub game_accounts: Json<GameAccounts>,
    pub has_account: bool,
    #[serde(skip)]
    pub sort: String,
}

/// Joueur cité par une autre ressource.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlayerRef {
    pub id: PlayerId,
    pub handle: String,
}

#[derive(Debug, Deserialize)]
pub struct NewPlayer {
    pub handle: String,
    pub country: Option<String>,
    #[serde(default)]
    pub game_accounts: GameAccounts,
}

#[derive(Debug, Deserialize)]
pub struct Change {
    pub handle: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub country: Option<Option<String>>,
    #[serde(default)]
    pub game_accounts: GameAccounts,
}

macro_rules! select {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(
            Player,
            r#"SELECT id AS "id: _", handle, country, game_accounts AS "game_accounts: _",
                      account_id IS NOT NULL AS "has_account!", lower(handle) AS "sort!"
               FROM players "# + $tail
            $(, $arg)*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: PlayerId) -> Result<Player> {
    found(select!("WHERE id = $1", id.0).fetch_optional(db).await?)
}

pub(crate) async fn of_account(db: &mut PgConnection, account: AccountId) -> Result<Option<Player>> {
    Ok(select!("WHERE account_id = $1", account.0).fetch_optional(db).await?)
}

/// `None` : ce joueur n'existe pas.
pub(crate) async fn has_account(db: &mut PgConnection, id: PlayerId) -> Result<Option<bool>> {
    Ok(query_scalar!(r#"SELECT account_id IS NOT NULL AS "has_account!" FROM players WHERE id = $1"#, id.0)
        .fetch_optional(db)
        .await?)
}

pub async fn list(db: &mut PgConnection, search: Option<&str>, paging: &Paging) -> Result<Page<Player>> {
    let (sort, id) = paging.after::<(String, PlayerId)>()?.unzip();
    let rows = select!(
        "WHERE ($1::text IS NULL OR handle ILIKE $1) AND ($2::text IS NULL OR (lower(handle), id) > ($2, $3::uuid))
         ORDER BY lower(handle), id LIMIT $4",
        pattern(search),
        sort,
        id.map(|id| id.0),
        paging.rows()
    )
    .fetch_all(db)
    .await?;
    paging.page(rows, |player| (player.sort.clone(), player.id))
}

/// Crée un joueur invité, sans compte.
pub async fn create(db: &mut PgConnection, new: &NewPlayer) -> Result<PlayerId> {
    let id: PlayerId = fresh();
    query!(
        "INSERT INTO players (id, handle, country, game_accounts) VALUES ($1, $2, $3, $4)",
        id.0,
        new.handle,
        new.country,
        Json(&new.game_accounts) as _
    )
    .execute(db)
    .await?;
    Ok(id)
}

/// Verrouille un joueur avant de le modifier.
pub async fn lock(db: &mut PgConnection, id: PlayerId) -> Result<Locked<Player>> {
    Ok(Locked(found(select!("WHERE id = $1 FOR UPDATE", id.0).fetch_optional(db).await?)?))
}

/// Les identifiants de plateforme reçus complètent ceux qui existent.
pub async fn update(db: &mut PgConnection, Locked(mut player): Locked<Player>, change: Change) -> Result<()> {
    player.game_accounts.extend(change.game_accounts);
    query!(
        "UPDATE players SET handle = $2, country = $3, game_accounts = $4, updated_at = now() WHERE id = $1",
        player.id.0,
        change.handle.unwrap_or(player.handle),
        change.country.unwrap_or(player.country),
        player.game_accounts as _
    )
    .execute(db)
    .await?;
    Ok(())
}
