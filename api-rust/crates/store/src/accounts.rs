use domain::{AccountId, AccountStatus, GlobalRole, Identity, Refusal, Timestamp};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::error::{Result, found};
use crate::page::{Page, Paging, pattern};
use crate::players::{self, Player};
use crate::{Locked, fresh, nullable};

#[derive(Clone, Debug, Serialize)]
pub struct Account {
    pub id: AccountId,
    pub email: Option<String>,
    pub locale: String,
    pub global_role: Option<GlobalRole>,
    pub status: AccountStatus,
    pub suspension_reason: Option<String>,
    pub created_at: Timestamp,
}

/// Compte et joueur de la personne connectée.
#[derive(Debug, Serialize)]
pub struct Profile {
    pub account: Account,
    pub player: Option<Player>,
}

pub struct NewAccount<'a> {
    pub email: &'a str,
    pub password_hash: &'a str,
    pub locale: &'a str,
    pub handle: &'a str,
}

#[derive(Debug, Deserialize)]
pub struct Change {
    #[serde(default, deserialize_with = "nullable")]
    pub global_role: Option<Option<GlobalRole>>,
    pub status: Option<AccountStatus>,
    #[serde(default, deserialize_with = "nullable")]
    pub suspension_reason: Option<Option<String>>,
}

macro_rules! select {
    ($tail:literal $(, $arg:expr)*) => {
        query_as!(
            Account,
            r#"SELECT a.id AS "id!: _", a.email, a.locale AS "locale!", a.global_role AS "global_role: _", a.status AS "status!: _",
                      a.suspension_reason, a.created_at AS "created_at!: _"
               FROM accounts a "# + $tail
            $(, $arg)*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: AccountId) -> Result<Account> {
    found(select!("WHERE a.id = $1", id.0).fetch_optional(db).await?)
}

pub async fn profile(db: &mut PgConnection, id: AccountId) -> Result<Profile> {
    Ok(Profile { account: get(&mut *db, id).await?, player: players::of_account(db, id).await? })
}

/// Crée un compte et son joueur.
pub async fn create(db: &mut PgConnection, new: NewAccount<'_>) -> Result<AccountId> {
    let id: AccountId = fresh();
    query!(
        "INSERT INTO accounts (id, email, password_hash, password_algo, locale, last_login_at) VALUES ($1, $2, $3, 'argon2id', $4, now())",
        id.0,
        new.email,
        new.password_hash,
        new.locale
    )
    .execute(&mut *db)
    .await?;
    query!("INSERT INTO players (id, account_id, handle) VALUES ($1, $2, $3)", fresh::<domain::PlayerId>().0, id.0, new.handle)
        .execute(db)
        .await?;
    Ok(id)
}

/// Comptes dont le courriel ou le pseudo contient ce texte.
pub async fn list(db: &mut PgConnection, search: Option<&str>, paging: &Paging) -> Result<Page<Account>> {
    let after: Option<AccountId> = paging.after()?;
    let rows = select!(
        "LEFT JOIN players p ON p.account_id = a.id
         WHERE ($1::text IS NULL OR a.email ILIKE $1 OR p.handle ILIKE $1) AND ($2::uuid IS NULL OR a.id > $2)
         ORDER BY a.id LIMIT $3",
        pattern(search),
        after.map(|id| id.0),
        paging.rows()
    )
    .fetch_all(db)
    .await?;
    paging.page(rows, |account| account.id)
}

/// Verrouille un compte avant de le modifier.
pub async fn lock(db: &mut PgConnection, id: AccountId) -> Result<Locked<Account>> {
    Ok(Locked(found(select!("WHERE a.id = $1 FOR UPDATE", id.0).fetch_optional(db).await?)?))
}

/// Change le rôle ou l'état. Un compte qui porte un rôle ne se modifie que par un administrateur, qui ne perd pas ainsi
/// son propre accès : l'instance garde un administrateur.
pub async fn update(db: &mut PgConnection, Locked(account): Locked<Account>, change: Change, by: &Identity) -> Result<()> {
    if (change.global_role.is_some() || account.global_role.is_some()) && !by.is(GlobalRole::Admin) {
        return Err(Refusal::Forbidden.into());
    }
    let id = account.id;
    let status = change.status.unwrap_or(account.status);
    let demoted = change.global_role.is_some_and(|role| role != account.global_role);
    if id == by.account && (demoted || status == AccountStatus::Suspended) {
        return Err(Refusal::Forbidden.into());
    }
    let reason = match (status, change.suspension_reason) {
        (AccountStatus::Active, Some(Some(_))) => {
            return Err(Refusal::field("/suspension_reason", "Un motif ne vaut que pour un compte suspendu.").into());
        }
        (AccountStatus::Active, _) => None,
        (AccountStatus::Suspended, Some(reason)) => reason,
        (AccountStatus::Suspended, None) => account.suspension_reason,
    };
    query!(
        "UPDATE accounts SET status = $2, suspension_reason = $3, global_role = $4, updated_at = now() WHERE id = $1",
        id.0,
        status.as_str(),
        reason,
        change.global_role.unwrap_or(account.global_role).map(GlobalRole::as_str)
    )
    .execute(&mut *db)
    .await?;
    if status == AccountStatus::Suspended {
        query!("DELETE FROM sessions WHERE account_id = $1", id.0).execute(&mut *db).await?;
        query!("DELETE FROM api_tokens WHERE account_id = $1", id.0).execute(db).await?;
    }
    Ok(())
}

/// Change le courriel ou la langue de son propre compte.
pub async fn update_own(db: &mut PgConnection, id: AccountId, email: Option<&str>, locale: Option<&str>) -> Result<()> {
    query!(
        "UPDATE accounts SET email = COALESCE($2, email), locale = COALESCE($3, locale), updated_at = now() WHERE id = $1",
        id.0,
        email,
        locale
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Donne un rôle global. `false` : aucun compte n'a ce courriel.
pub async fn grant(db: &mut PgConnection, email: &str, role: GlobalRole) -> Result<bool> {
    let changed =
        query!("UPDATE accounts SET global_role = $2, updated_at = now() WHERE lower(email) = lower($1)", email, role.as_str())
            .execute(db)
            .await?;
    Ok(changed.rows_affected() > 0)
}

pub async fn active_by_email(db: &mut PgConnection, email: &str) -> Result<Option<AccountId>> {
    let id = query_scalar!("SELECT id FROM accounts WHERE lower(email) = lower($1) AND status = 'active'", email)
        .fetch_optional(db)
        .await?;
    Ok(id.map(AccountId))
}
