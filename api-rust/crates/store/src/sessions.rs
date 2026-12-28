//! Sessions du navigateur et jetons personnels (ADR 0009). La base n'en garde que l'empreinte SHA-256.

use std::net::IpAddr;

use bracket::text_enum;
use domain::{AccountId, GlobalRole, Identity, PlayerId, Timestamp, TokenId};
use serde::{Deserialize, Serialize};
use sqlx::types::ipnetwork::IpNetwork;
use sqlx::{PgConnection, query, query_as};
use uuid::Uuid;

use crate::{Result, fresh};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(pub Uuid);

/// Personne reconnue, et par quel moyen.
#[derive(Clone, Copy, Debug)]
pub struct Authenticated {
    pub identity: Identity,
    pub can_write: bool,
    /// `None` : jeton personnel.
    pub session: Option<SessionId>,
}

pub async fn open(db: &mut PgConnection, account: AccountId, hash: &[u8], ip: IpAddr, agent: &str, days: i32) -> Result<()> {
    query!(
        "INSERT INTO sessions (id, account_id, token_hash, ip, user_agent, expires_at) VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6))",
        Uuid::now_v7(),
        account.0,
        hash,
        IpNetwork::from(ip),
        agent,
        days
    )
    .execute(&mut *db)
    .await?;
    query!("DELETE FROM sessions WHERE account_id = $1 AND expires_at < now()", account.0).execute(db).await?;
    Ok(())
}

pub async fn close(db: &mut PgConnection, session: SessionId) -> Result<()> {
    query!("DELETE FROM sessions WHERE id = $1", session.0).execute(db).await?;
    Ok(())
}

pub async fn by_cookie(db: &mut PgConnection, hash: &[u8]) -> Result<Option<Authenticated>> {
    let row = query!(
        r#"SELECT s.id AS "id!", s.last_seen_at < now() - interval '5 min' AS "stale!", a.id AS "account_id!",
                  a.global_role AS "role: GlobalRole", p.id AS "player_id?"
           FROM sessions s JOIN accounts a ON a.id = s.account_id LEFT JOIN players p ON p.account_id = a.id
           WHERE s.token_hash = $1 AND s.expires_at > now() AND a.status = 'active'"#,
        hash
    );
    let Some(row) = row.fetch_optional(&mut *db).await? else { return Ok(None) };
    if row.stale {
        query!("UPDATE sessions SET last_seen_at = now() WHERE id = $1", row.id).execute(db).await?;
    }
    let identity = Identity { account: AccountId(row.account_id), player: row.player_id.map(PlayerId), role: row.role };
    Ok(Some(Authenticated { identity, can_write: true, session: Some(SessionId(row.id)) }))
}

pub async fn by_token(db: &mut PgConnection, hash: &[u8]) -> Result<Option<Authenticated>> {
    let row = query!(
        r#"SELECT t.id AS "id!", 'write' = ANY (t.scopes) AS "can_write!", a.id AS "account_id!", a.global_role AS "role: GlobalRole", p.id AS "player_id?",
                  t.last_used_at IS NULL OR t.last_used_at < now() - interval '5 min' AS "stale!"
           FROM api_tokens t JOIN accounts a ON a.id = t.account_id LEFT JOIN players p ON p.account_id = a.id
           WHERE t.token_hash = $1 AND (t.expires_at IS NULL OR t.expires_at > now()) AND a.status = 'active'"#,
        hash
    );
    let Some(row) = row.fetch_optional(&mut *db).await? else { return Ok(None) };
    if row.stale {
        query!("UPDATE api_tokens SET last_used_at = now() WHERE id = $1", row.id).execute(db).await?;
    }
    let identity = Identity { account: AccountId(row.account_id), player: row.player_id.map(PlayerId), role: row.role };
    Ok(Some(Authenticated { identity, can_write: row.can_write, session: None }))
}

text_enum!(Scope {
    Read => "read",
    Write => "write",
});

#[derive(Debug, Serialize)]
pub struct Token {
    pub id: TokenId,
    pub name: String,
    pub scopes: Vec<String>,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize)]
pub struct NewToken {
    pub name: String,
    pub scopes: Vec<Scope>,
    pub expires_at: Option<Timestamp>,
}

pub async fn tokens(db: &mut PgConnection, account: AccountId) -> Result<Vec<Token>> {
    let rows = query_as!(
        Token,
        r#"SELECT id AS "id: _", name, scopes, created_at AS "created_at: _", last_used_at AS "last_used_at: _", expires_at AS "expires_at: _"
           FROM api_tokens WHERE account_id = $1 ORDER BY id DESC"#,
        account.0
    );
    Ok(rows.fetch_all(db).await?)
}

pub async fn create_token(db: &mut PgConnection, account: AccountId, hash: &[u8], new: &NewToken) -> Result<Token> {
    let scopes: Vec<String> = new.scopes.iter().map(ToString::to_string).collect();
    let row = query_as!(
        Token,
        r#"INSERT INTO api_tokens (id, account_id, name, token_hash, scopes, expires_at) VALUES ($1, $2, $3, $4, $5, $6)
           RETURNING id AS "id: _", name, scopes, created_at AS "created_at: _", last_used_at AS "last_used_at: _", expires_at AS "expires_at: _""#,
        fresh::<TokenId>().0,
        account.0,
        new.name,
        hash,
        &scopes,
        new.expires_at.map(|date| date.0)
    );
    Ok(row.fetch_one(db).await?)
}

/// `false` : ce compte n'a pas ce jeton.
pub async fn delete_token(db: &mut PgConnection, account: AccountId, id: TokenId) -> Result<bool> {
    let deleted = query!("DELETE FROM api_tokens WHERE id = $1 AND account_id = $2", id.0, account.0).execute(db).await?;
    Ok(deleted.rows_affected() > 0)
}

pub async fn delete_tokens(db: &mut PgConnection, account: AccountId) -> Result<()> {
    query!("DELETE FROM api_tokens WHERE account_id = $1", account.0).execute(db).await?;
    Ok(())
}
