use axum::http::{StatusCode, header};
use domain::TokenId;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use store::accounts::{self, NewAccount};
use store::passwords;
use store::sessions::{self, NewToken, Token};

use crate::call::{Call, Result, cookie};
use crate::problem::Problem;
use crate::reply::Reply;
use crate::secrets;

#[derive(Serialize)]
struct Health<'a> {
    status: &'static str,
    implementation: &'static str,
    contract_version: &'a str,
}

pub async fn health(call: Call) -> Result {
    sqlx::query("SELECT 1").execute(&mut *call.db().await?).await?;
    Ok(Reply::ok(Health { status: "ok", implementation: "rust", contract_version: &call.app.contract.version }))
}

#[derive(Deserialize)]
struct RegisterInput {
    email: String,
    password: String,
    handle: String,
    locale: Option<String>,
}

pub async fn register(call: Call) -> Result {
    let input: RegisterInput = call.body()?;
    // Avant le calcul de l'empreinte, puis de nouveau sous verrou.
    check_registrations(&call, &mut *call.db().await?).await?;
    let password_hash = call.app.passwords.hash(&input.password).await?;
    let locale = input.locale.as_deref().unwrap_or("fr");
    let new = NewAccount { email: &input.email, password_hash: &password_hash, locale, handle: &input.handle };
    let mut tx = call.begin().await?;
    passwords::lock_attempts(&mut tx, call.ip()).await?;
    check_registrations(&call, &mut tx).await?;
    passwords::count_registration(&mut tx, call.ip(), call.app.settings.limits.minutes).await?;
    let account = accounts::create(&mut tx, new).await?;
    let cookie = call.open_session(&mut tx, account).await?;
    let profile = accounts::profile(&mut tx, account).await?;
    tx.commit().await?;
    Reply::ok(profile).created().with(header::SET_COOKIE, &cookie)
}

async fn check_registrations(call: &Call, db: &mut PgConnection) -> Result<()> {
    let limits = call.app.settings.limits;
    if passwords::registrations(db, call.ip(), limits.minutes).await? >= limits.per_ip {
        return Err(Problem::rate_limited(60 * limits.minutes.unsigned_abs()));
    }
    Ok(())
}

#[derive(Deserialize)]
struct LoginInput {
    identifier: String,
    password: String,
}

pub async fn login(call: Call) -> Result {
    let LoginInput { identifier, password } = call.body()?;
    let mut tx = call.begin().await?;
    if let Some(seconds) = passwords::reserve(&mut tx, call.ip(), &identifier, call.app.settings.limits).await? {
        return Err(Problem::rate_limited(seconds));
    }
    let known = passwords::find(&mut tx, &identifier).await?;
    // Validé avant le calcul de l'empreinte, qui est long : l'essai compte déjà.
    tx.commit().await?;
    let matches = call.app.passwords.matches(known.as_ref(), &password).await?;
    let known = known.filter(|_| matches).ok_or_else(Problem::invalid_credentials)?;
    passwords::forget(&mut *call.db().await?, call.ip(), &identifier).await?;
    if known.status != domain::AccountStatus::Active {
        return Err(Problem::new(StatusCode::FORBIDDEN, "account-suspended"));
    }
    let hash = if secrets::is_outdated(&known) { Some(call.app.passwords.hash(&password).await?) } else { None };
    let mut tx = call.begin().await?;
    if !passwords::hold(&mut tx, known.account, known.hash.as_deref()).await? {
        return Err(Problem::invalid_credentials());
    }
    passwords::accept(&mut tx, known.account, hash.as_deref()).await?;
    let cookie = call.open_session(&mut tx, known.account).await?;
    let profile = accounts::profile(&mut tx, known.account).await?;
    tx.commit().await?;
    Reply::ok(profile).with(header::SET_COOKIE, &cookie)
}

pub async fn logout(call: Call) -> Result {
    match call.session() {
        None => Ok(Reply::none()),
        Some(session) => {
            sessions::close(&mut *call.db().await?, session).await?;
            Reply::none().with(header::SET_COOKIE, &cookie("", 0))
        }
    }
}

#[derive(Deserialize)]
struct ResetInput {
    email: String,
}

/// Répond toujours la même chose, pour ne pas dire qui a un compte. Le code vient ensuite de la
/// commande `password-reset`.
pub async fn request_password_reset(call: Call) -> Result {
    let input: ResetInput = call.body()?;
    if let Some(account) = accounts::active_by_email(&mut *call.db().await?, &input.email).await? {
        tracing::warn!("Réinitialisation du mot de passe demandée pour le compte {account}.");
    }
    Ok(Reply::none().status(StatusCode::ACCEPTED))
}

#[derive(Deserialize)]
struct ConfirmInput {
    token: String,
    password: String,
}

/// Ferme toutes les sessions et révoque tous les jetons : le mot de passe a pu être volé (ADR 0009).
pub async fn confirm_password_reset(call: Call) -> Result {
    let input: ConfirmInput = call.body()?;
    let mut tx = call.begin().await?;
    let account = passwords::use_reset(&mut tx, &secrets::digest(&input.token)).await?;
    let account = account.ok_or_else(|| Problem::field("/token", "Lien inconnu, déjà utilisé ou expiré."))?;
    let hash = call.app.passwords.hash(&input.password).await?;
    passwords::replace(&mut tx, account, &hash, None).await?;
    sessions::delete_tokens(&mut tx, account).await?;
    tx.commit().await?;
    Ok(Reply::none())
}

pub async fn me(call: Call) -> Result {
    Ok(Reply::ok(accounts::profile(&mut *call.db().await?, call.me()?.account).await?))
}

#[derive(Deserialize)]
struct MePatch {
    email: Option<String>,
    locale: Option<String>,
    password: Option<String>,
    current_password: Option<String>,
}

/// Un nouveau mot de passe ferme les autres sessions, et garde les jetons (ADR 0009).
pub async fn update_me(call: Call) -> Result {
    let account = call.me()?.account;
    let input: MePatch = call.body()?;
    let must_confirm = input.email.is_some() || input.password.is_some();
    let mut current_hash = None;
    if must_confirm {
        let current = input.current_password.ok_or_else(|| Problem::field("/current_password", "Champ obligatoire."))?;
        current_hash = call.confirm_password(&current).await?;
    }
    let hash = match &input.password {
        Some(password) => Some(call.app.passwords.hash(password).await?),
        None => None,
    };
    let mut tx = call.begin().await?;
    if must_confirm && !passwords::hold(&mut tx, account, current_hash.as_deref()).await? {
        return Err(Problem::invalid_credentials());
    }
    accounts::update_own(&mut tx, account, input.email.as_deref(), input.locale.as_deref()).await?;
    if let Some(hash) = hash {
        passwords::replace(&mut tx, account, &hash, call.session()).await?;
    }
    let profile = accounts::profile(&mut tx, account).await?;
    tx.commit().await?;
    Ok(Reply::ok(profile))
}

pub async fn tokens(call: Call) -> Result {
    Ok(Reply::items(sessions::tokens(&mut *call.db().await?, call.me()?.account).await?))
}

#[derive(Serialize)]
struct CreatedToken {
    #[serde(flatten)]
    token: Token,
    /// Montré cette seule fois.
    #[serde(rename = "token")]
    secret: String,
}

pub async fn create_token(call: Call) -> Result {
    let input: NewToken = call.body()?;
    let secret = secrets::secret();
    let token = sessions::create_token(&mut *call.db().await?, call.me()?.account, &secrets::digest(&secret), &input).await?;
    Ok(Reply::ok(CreatedToken { token, secret }).created())
}

pub async fn delete_token(call: Call) -> Result {
    let id: TokenId = call.id("token_id")?;
    if sessions::delete_token(&mut *call.db().await?, call.me()?.account, id).await? {
        Ok(Reply::none())
    } else {
        Err(Problem::not_found())
    }
}
