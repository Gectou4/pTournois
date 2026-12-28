use std::net::IpAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderName, Method, StatusCode, header};
use domain::{GlobalRole, Identity};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use sqlx::pool::PoolConnection;
use sqlx::{Connection as _, PgConnection, Postgres, Transaction};
use store::sessions::{self, Authenticated, SessionId};
use store::{Paging, passwords};
use uuid::Uuid;

use crate::App;
use crate::contract::{Access, Operation};
use crate::problem::Problem;
use crate::reply::Reply;
use crate::secrets;

pub type Result<T = Reply> = std::result::Result<T, Problem>;

pub const COOKIE: &str = "ptournois_session";
/// Durée d'une session, en jours.
const DAYS: i32 = 30;
/// Un jeton ne change rien à la session : `logout` répond 204 quelle que soit sa portée (ADR 0009).
const LOGOUT: &str = "logout";

/// Requête d'une opération du contrat, dont l'origine et l'identité sont déjà vérifiées.
///
/// Le corps et les paramètres ne sont validés qu'à leur lecture : une personne sans droit reçoit un
/// `403`, pas la liste de ses erreurs de saisie.
#[derive(Debug)]
pub struct Call {
    pub app: Arc<App>,
    operation: Arc<Operation>,
    request: Request,
    who: Option<Authenticated>,
}

#[derive(Debug)]
pub struct Request {
    pub method: Method,
    pub headers: HeaderMap,
    pub path: Vec<(String, String)>,
    pub query: String,
    pub body: Bytes,
    pub ip: IpAddr,
}

/// Paramètres de requête, valides.
#[derive(Debug)]
pub struct Query(Map<String, Value>);

impl Request {
    fn header(&self, name: HeaderName) -> &str {
        self.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
    }

    fn bearer(&self) -> Option<&str> {
        let (scheme, token) = self.header(header::AUTHORIZATION).split_once(' ')?;
        let token = token.trim_start_matches(' ');
        (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() && !token.contains(char::is_whitespace)).then_some(token)
    }

    fn cookie(&self) -> Option<&str> {
        let cookies = self.headers.get_all(header::COOKIE).into_iter().filter_map(|value| value.to_str().ok());
        let mut pairs = cookies.flat_map(|value| value.split(';')).filter_map(|pair| pair.trim().split_once('='));
        pairs.find(|(name, value)| *name == COOKIE && !value.is_empty()).map(|(_, value)| value)
    }

    /// Le navigateur joint le cookie tout seul : l'origine prouve que la page appelante est connue (ADR 0009).
    fn check_origin(&self, allowed: &[String]) -> Result<()> {
        let Some(origin) = self.headers.get(header::ORIGIN) else { return Ok(()) };
        if self.method.is_safe() || self.bearer().is_some() {
            return Ok(());
        }
        let origin = origin.to_str().unwrap_or_default();
        let host = self.header(header::HOST);
        if origin == format!("http://{host}") || allowed.iter().any(|known| known == origin) {
            Ok(())
        } else {
            Err(Problem::new(StatusCode::FORBIDDEN, "origin-not-allowed"))
        }
    }

    async fn identify(&self, db: &mut PgConnection) -> Result<Option<Authenticated>> {
        Ok(match (self.bearer(), self.cookie()) {
            (Some(token), _) => sessions::by_token(db, &secrets::digest(token)).await?,
            (None, Some(cookie)) => sessions::by_cookie(db, &secrets::digest(cookie)).await?,
            (None, None) => None,
        })
    }
}

impl Call {
    /// Applique les règles communes du contrat, avant l'opération.
    pub async fn accept(app: Arc<App>, operation: Arc<Operation>, request: Request) -> Result<Self> {
        request.check_origin(&app.settings.allowed_origins)?;
        let has_credentials = request.bearer().is_some() || request.cookie().is_some();
        let who = if operation.access != Access::Public && has_credentials {
            request.identify(&mut *app.db.acquire().await?).await?
        } else {
            None
        };
        if operation.access == Access::Required && who.is_none() {
            return Err(Problem::unauthenticated());
        }
        if who.is_some_and(|who| !who.can_write) && !request.method.is_safe() && operation.id != LOGOUT {
            return Err(Problem::forbidden());
        }
        Ok(Self { app, operation, request, who })
    }

    pub async fn db(&self) -> Result<PoolConnection<Postgres>> {
        Ok(self.app.db.acquire().await?)
    }

    pub async fn begin(&self) -> Result<Transaction<'static, Postgres>> {
        Ok(self.app.db.begin().await?)
    }

    /// Lit plusieurs tables dans un même état de la base, sans croiser une écriture en cours.
    pub async fn snapshot<'a>(&self, db: &'a mut PgConnection) -> Result<Transaction<'a, Postgres>> {
        Ok(db.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY").await?)
    }

    pub const fn ip(&self) -> IpAddr {
        self.request.ip
    }

    /// Personne connue, s'il y en a une.
    pub fn identity(&self) -> Option<&Identity> {
        self.who.as_ref().map(|who| &who.identity)
    }

    pub fn me(&self) -> Result<&Identity> {
        self.identity().ok_or_else(Problem::unauthenticated)
    }

    /// `None` avec un jeton personnel.
    pub fn session(&self) -> Option<SessionId> {
        self.who.and_then(|who| who.session)
    }

    pub fn has_role(&self, role: GlobalRole) -> bool {
        self.identity().is_some_and(|me| me.is(role))
    }

    pub fn require_role(&self, role: GlobalRole) -> Result<()> {
        if self.has_role(role) { Ok(()) } else { Err(Problem::forbidden()) }
    }

    fn parameter(&self, name: &str) -> &str {
        self.request.path.iter().find(|(known, _)| known == name).map_or("", |(_, value)| value)
    }

    /// Identifiant du chemin ; un texte qui n'en est pas un ne désigne rien.
    pub fn id<T: From<Uuid>>(&self, name: &str) -> Result<T> {
        let value = self.parameter(name);
        let id = Uuid::try_parse(value).ok().filter(|_| value.len() == 36);
        id.map(T::from).ok_or_else(Problem::not_found)
    }

    /// Numéro de tour, dans le chemin.
    pub fn round(&self) -> Result<i32> {
        let value = self.parameter("round");
        let canonical = |round: &i32| *round > 0 && round.to_string() == value;
        value.parse().ok().filter(canonical).ok_or_else(Problem::not_found)
    }

    pub fn body<T: DeserializeOwned>(&self) -> Result<T> {
        let body = self.operation.body(self.request.header(header::CONTENT_TYPE), &self.request.body)?;
        serde_json::from_value(body).map_err(|error| {
            tracing::debug!("{} : {error}", self.operation.id);
            Problem::field("", "Valeur refusée.")
        })
    }

    pub fn query(&self) -> Result<Query> {
        self.operation.query(&self.request.query).map(Query)
    }

    /// Refuse une écriture faite à partir d'une version dépassée.
    pub fn check_version(&self, version: i32) -> Result<()> {
        let Some(header) = self.request.headers.get(header::IF_MATCH) else { return Ok(()) };
        let known = format!("\"{version}\"");
        let mut versions = header.to_str().unwrap_or_default().split(',').map(str::trim);
        if versions.any(|version| version == "*" || version == known) {
            Ok(())
        } else {
            Err(Problem::new(StatusCode::PRECONDITION_FAILED, "stale-version"))
        }
    }

    /// Ouvre une session et rend son cookie.
    pub async fn open_session(&self, db: &mut PgConnection, account: domain::AccountId) -> Result<String> {
        let secret = secrets::secret();
        let agent = self.request.headers.get(header::USER_AGENT).map(|agent| String::from_utf8_lossy(agent.as_bytes()));
        let agent: String = agent.unwrap_or_default().chars().take(500).collect();
        sessions::open(db, account, &secrets::digest(&secret), self.ip(), &agent, DAYS).await?;
        Ok(cookie(&secret, i64::from(DAYS) * 86_400))
    }

    /// Vérifie le mot de passe actuel de la personne et rend son empreinte.
    pub async fn confirm_password(&self, password: &str) -> Result<Option<String>> {
        let known = passwords::of_account(&mut *self.db().await?, self.me()?.account).await?;
        if self.app.passwords.matches(known.as_ref(), password).await? {
            Ok(known.and_then(|known| known.hash))
        } else {
            Err(Problem::invalid_credentials())
        }
    }
}

/// Cookie de session ; une durée nulle l'efface.
pub fn cookie(secret: &str, seconds: i64) -> String {
    format!("{COOKIE}={secret}; Path=/; Max-Age={seconds}; HttpOnly; Secure; SameSite=Lax")
}

impl Query {
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let value = self.0.get(name).cloned().map(serde_json::from_value).transpose();
        value.map_err(|_| Problem::field(format!("/{name}"), "Valeur refusée."))
    }

    pub fn search(&self) -> Option<&str> {
        self.0.get("q").and_then(Value::as_str)
    }

    pub fn paging(&self) -> Result<Paging> {
        Ok(Paging { limit: self.get("limit")?.unwrap_or(50), cursor: self.get("cursor")? })
    }
}
