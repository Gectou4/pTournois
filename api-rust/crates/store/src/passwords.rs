//! Empreintes de mots de passe, essais de connexion et codes de réinitialisation (ADR 0007 et 0009).

use std::net::IpAddr;

use bracket::text_enum;
use domain::{AccountId, AccountStatus};
use sqlx::types::ipnetwork::IpNetwork;
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::Result;
use crate::sessions::SessionId;

text_enum!(Algorithm {
    Argon2id => "argon2id",
    Bcrypt => "bcrypt",
    LegacyMd5 => "legacy_md5",
});

#[derive(Debug)]
pub struct Credentials {
    pub account: AccountId,
    pub hash: Option<String>,
    pub algorithm: Option<Algorithm>,
    pub status: AccountStatus,
}

/// Compte désigné par un courriel ou un pseudo. Un pseudo peut ressembler au courriel d'un autre : le courriel l'emporte.
pub async fn find(db: &mut PgConnection, identifier: &str) -> Result<Option<Credentials>> {
    let row = query_as!(
        Credentials,
        r#"SELECT a.id AS "account!: _", a.password_hash AS hash, a.password_algo AS "algorithm: _", a.status AS "status!: _"
           FROM accounts a LEFT JOIN players p ON p.account_id = a.id
           WHERE lower(a.email) = lower($1) OR lower(p.handle) = lower($1)
           ORDER BY (lower(a.email) = lower($1)) IS TRUE DESC LIMIT 1"#,
        identifier
    );
    Ok(row.fetch_optional(db).await?)
}

pub async fn of_account(db: &mut PgConnection, account: AccountId) -> Result<Option<Credentials>> {
    let row = query_as!(
        Credentials,
        r#"SELECT id AS "account: _", password_hash AS hash, password_algo AS "algorithm: _", status AS "status: _"
           FROM accounts WHERE id = $1"#,
        account.0
    );
    Ok(row.fetch_optional(db).await?)
}

/// Essais permis à une adresse pendant une fenêtre.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub minutes: i32,
    /// Essais ratés avec le même identifiant.
    pub per_identifier: i64,
    /// Essais ratés en tout, et comptes créés.
    pub per_ip: i64,
}

/// Essais ratés d'une adresse.
struct Failures {
    total: i64,
    same: i64,
    /// Secondes avant que le plus ancien essai ne compte plus.
    wait: i32,
}

/// Une adresse à la fois, jusqu'à la fin de la transaction : des requêtes simultanées ne dépassent pas les limites.
pub async fn lock_attempts(db: &mut PgConnection, ip: IpAddr) -> Result<()> {
    query!("SELECT pg_advisory_xact_lock(hashtextextended(host($1::inet), 0))", IpNetwork::from(ip)).execute(db).await?;
    Ok(())
}

/// Compte l'essai comme raté avant de vérifier le mot de passe ; [`forget`] l'efface en cas de succès.
/// `Some` : trop d'essais, avec les secondes à attendre. À appeler dans une transaction.
pub async fn reserve(db: &mut PgConnection, ip: IpAddr, identifier: &str, limits: Limits) -> Result<Option<u32>> {
    lock_attempts(&mut *db, ip).await?;
    let failures = failures(&mut *db, ip, identifier, limits.minutes).await?;
    if failures.same >= limits.per_identifier || failures.total >= limits.per_ip {
        return Ok(Some(failures.wait.max(1).unsigned_abs()));
    }
    query!("INSERT INTO login_failures (ip, identifier) VALUES ($1, lower($2))", IpNetwork::from(ip), identifier)
        .execute(db)
        .await?;
    Ok(None)
}

/// Compte les essais récents, après avoir oublié ceux d'hier.
async fn failures(db: &mut PgConnection, ip: IpAddr, identifier: &str, minutes: i32) -> Result<Failures> {
    let ip = IpNetwork::from(ip);
    query!("DELETE FROM login_failures WHERE ip = $1 AND failed_at < now() - interval '1 day'", ip).execute(&mut *db).await?;
    let failures = query_as!(
        Failures,
        r#"SELECT count(*) AS "total!", count(*) FILTER (WHERE identifier = lower($2)) AS "same!",
                  COALESCE(ceil(extract(epoch FROM min(failed_at) + make_interval(mins => $3) - now())), 0)::int AS "wait!"
           FROM login_failures WHERE ip = $1 AND failed_at > now() - make_interval(mins => $3)"#,
        ip,
        identifier,
        minutes
    );
    Ok(failures.fetch_one(db).await?)
}

/// Mot de passe juste : oublie les essais ratés avec cet identifiant.
pub async fn forget(db: &mut PgConnection, ip: IpAddr, identifier: &str) -> Result<()> {
    query!("DELETE FROM login_failures WHERE ip = $1 AND identifier = lower($2)", IpNetwork::from(ip), identifier)
        .execute(db)
        .await?;
    Ok(())
}

/// Verrouille le compte si cette empreinte, vérifiée hors transaction, est encore la sienne.
/// `false` : le mot de passe a changé entre-temps, ou le compte n'est plus actif.
pub async fn hold(db: &mut PgConnection, account: AccountId, hash: Option<&str>) -> Result<bool> {
    let held = query_scalar!(
        "SELECT id FROM accounts WHERE id = $1 AND password_hash = $2 AND status = 'active' FOR UPDATE",
        account.0,
        hash
    );
    Ok(held.fetch_optional(db).await?.is_some())
}

/// Connexion réussie : remplace l'empreinte s'il le faut.
pub async fn accept(db: &mut PgConnection, account: AccountId, hash: Option<&str>) -> Result<()> {
    query!(
        "UPDATE accounts SET last_login_at = now(), password_hash = COALESCE($2, password_hash),
                password_algo = CASE WHEN $2::text IS NULL THEN password_algo ELSE 'argon2id' END
         WHERE id = $1",
        account.0,
        hash
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Comptes créés depuis cette adresse pendant les dernières minutes, que leur session soit fermée ou non (ADR 0009).
pub async fn registrations(db: &mut PgConnection, ip: IpAddr, minutes: i32) -> Result<i64> {
    let total = query_scalar!(
        r#"SELECT count(*) AS "total!" FROM registrations WHERE ip = $1 AND created_at > now() - make_interval(mins => $2)"#,
        IpNetwork::from(ip),
        minutes
    );
    Ok(total.fetch_one(db).await?)
}

/// Note une inscription, et efface celles qui ne comptent plus sans attendre une autre requête.
pub async fn count_registration(db: &mut PgConnection, ip: IpAddr, minutes: i32) -> Result<()> {
    query!(
        "DELETE FROM registrations WHERE id IN (
             SELECT id FROM registrations WHERE created_at <= now() - make_interval(mins => $1) FOR UPDATE SKIP LOCKED)",
        minutes
    )
    .execute(&mut *db)
    .await?;
    query!("INSERT INTO registrations (ip) VALUES ($1)", IpNetwork::from(ip)).execute(db).await?;
    Ok(())
}

/// Remplace l'empreinte, ferme les sessions sauf `keep` et annule les codes en attente.
pub async fn replace(db: &mut PgConnection, account: AccountId, hash: &str, keep: Option<SessionId>) -> Result<()> {
    query!(
        "UPDATE accounts SET password_hash = $2, password_algo = 'argon2id', updated_at = now() WHERE id = $1",
        account.0,
        hash
    )
    .execute(&mut *db)
    .await?;
    query!("DELETE FROM sessions WHERE account_id = $1 AND id IS DISTINCT FROM $2", account.0, keep.map(|id| id.0))
        .execute(&mut *db)
        .await?;
    query!("UPDATE password_resets SET used_at = now() WHERE account_id = $1 AND used_at IS NULL", account.0).execute(db).await?;
    Ok(())
}

/// Crée un code ; les précédents ne valent plus.
pub async fn create_reset(db: &mut PgConnection, account: AccountId, token_hash: &[u8], hours: i32) -> Result<()> {
    query!("DELETE FROM password_resets WHERE account_id = $1", account.0).execute(&mut *db).await?;
    query!(
        "INSERT INTO password_resets (token_hash, account_id, expires_at) VALUES ($1, $2, now() + make_interval(hours => $3))",
        token_hash,
        account.0,
        hours
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Consomme un code. `None` : inconnu, déjà utilisé, expiré, ou celui d'un compte suspendu.
pub async fn use_reset(db: &mut PgConnection, token_hash: &[u8]) -> Result<Option<AccountId>> {
    let account = query_scalar!(
        "UPDATE password_resets r SET used_at = now() FROM accounts a
         WHERE r.token_hash = $1 AND r.used_at IS NULL AND r.expires_at > now() AND a.id = r.account_id AND a.status = 'active'
         RETURNING r.account_id",
        token_hash
    );
    Ok(account.fetch_optional(db).await?.map(AccountId))
}
