use std::borrow::Cow;

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::Refusal;
use serde::Serialize;

/// Erreur du contrat (RFC 9457).
#[derive(Debug)]
pub struct Problem {
    status: StatusCode,
    code: &'static str,
    detail: Option<Cow<'static, str>>,
    errors: Vec<FieldError>,
    /// Secondes à attendre avant un nouvel essai.
    retry_after: Option<u32>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct FieldError {
    /// JSON Pointer dans le corps, ou `/<paramètre>`.
    pub pointer: String,
    pub detail: Cow<'static, str>,
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(rename = "type")]
    kind: String,
    title: &'static str,
    status: u16,
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    errors: &'a [FieldError],
}

impl Problem {
    pub const fn new(status: StatusCode, code: &'static str) -> Self {
        Self { status, code, detail: None, errors: Vec::new(), retry_after: None }
    }

    pub const fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not-found")
    }

    pub const fn method_not_allowed() -> Self {
        Self::new(StatusCode::METHOD_NOT_ALLOWED, "method-not-allowed")
    }

    pub const fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden")
    }

    pub const fn unauthenticated() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthenticated")
    }

    pub const fn invalid_credentials() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "invalid-credentials")
    }

    pub const fn unavailable() -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    }

    pub fn rate_limited(seconds: u32) -> Self {
        Self { retry_after: Some(seconds), ..Self::new(StatusCode::TOO_MANY_REQUESTS, "rate-limited") }
    }

    pub fn invalid(errors: Vec<FieldError>) -> Self {
        Self { errors, ..Self::new(StatusCode::UNPROCESSABLE_ENTITY, "validation-failed") }
    }

    pub fn field(pointer: impl Into<String>, detail: impl Into<Cow<'static, str>>) -> Self {
        Self::invalid(vec![FieldError { pointer: pointer.into(), detail: detail.into() }])
    }

    /// Cause journalisée, jamais montrée à l'appelant.
    pub fn internal(cause: &dyn std::fmt::Display) -> Self {
        tracing::error!("{cause}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal-error")
    }

    #[cfg(test)]
    pub fn errors(&self) -> &[FieldError] {
        &self.errors
    }

    fn title(&self) -> &'static str {
        match self.code {
            "account-suspended" => "Compte suspendu",
            "already-exists" => "Existe déjà",
            "challenge-already-open" => "Défi déjà ouvert",
            "challenge-limit-reached" => "Trop de défis ouverts",
            "downstream-started" => "Une rencontre suivante a commencé",
            "draw-not-allowed" => "Nul interdit",
            "forbidden" => "Droits insuffisants",
            "internal-error" => "Erreur interne",
            "invalid-config" => "Configuration invalide",
            "invalid-credentials" => "Identifiants refusés",
            "invalid-result" => "Résultat invalide",
            "invalid-transition" => "Changement d'état impossible",
            "match-not-ready" => "Rencontre pas prête",
            "method-not-allowed" => "Méthode non prise en charge",
            "not-enough-entries" => "Pas assez de participants",
            "not-found" => "Ressource absente",
            "not-your-turn" => "Ce n'est pas votre tour",
            "origin-not-allowed" => "Origine non autorisée",
            "owner-cannot-leave" => "Le propriétaire ne peut pas partir",
            "player-already-entered" => "Joueur déjà inscrit",
            "rate-limited" => "Trop de tentatives",
            "rating-gap-too-large" => "Écart de cote trop grand",
            "registration-closed" => "Inscriptions fermées",
            "rematch-too-soon" => "Revanche trop rapprochée",
            "round-not-complete" => "Tour en cours",
            "stage-complete" => "Étape terminée",
            "invitation-required" => "Invitation nécessaire",
            "stage-locked" => "Étape verrouillée",
            "stage-not-complete" => "Étape non terminée",
            "stale-version" => "Version dépassée",
            "tournament-locked" => "Tournoi verrouillé",
            "unauthenticated" => "Authentification requise",
            "unavailable" => "Service indisponible",
            "validation-failed" => "Requête invalide",
            _ => "Opération impossible",
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let body = Body {
            kind: format!("/problems/{}", self.code),
            title: self.title(),
            status: self.status.as_u16(),
            code: self.code,
            detail: self.detail.as_deref(),
            errors: &self.errors,
        };
        let mut response = (self.status, Json(body)).into_response();
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
        if let Some(seconds) = self.retry_after {
            response.headers_mut().insert(header::RETRY_AFTER, seconds.into());
        }
        response
    }
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::NotFound => Self::not_found(),
            Refusal::Forbidden => Self::forbidden(),
            Refusal::Conflict { code, detail } => Self { detail, ..Self::new(StatusCode::CONFLICT, code.as_str()) },
            Refusal::Field { pointer, detail } => Self::field(pointer, detail),
            Refusal::Engine(error) => {
                let status = match error.code() {
                    "invalid-config" | "invalid-result" | "draw-not-allowed" => StatusCode::UNPROCESSABLE_ENTITY,
                    _ => StatusCode::CONFLICT,
                };
                Self::new(status, error.code())
            }
        }
    }
}

impl From<store::Error> for Problem {
    fn from(error: store::Error) -> Self {
        match error {
            store::Error::Refused(refusal) => refusal.into(),
            store::Error::Sql(error) => error.into(),
            store::Error::Corrupt(_) => Self::internal(&error),
        }
    }
}

impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        let state = match &error {
            sqlx::Error::Database(database) => database.code().unwrap_or_default().into_owned(),
            sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) | sqlx::Error::Tls(_) => "08".to_owned(),
            _ => String::new(),
        };
        match state.as_bytes() {
            b"23505" => Self::new(StatusCode::CONFLICT, "already-exists"),
            // Connexion perdue, transaction à refaire ou serveur qui s'arrête.
            [b'0', b'8', ..] | [b'4', b'0', ..] | [b'5', b'7', ..] | [b'5', b'3', ..] => {
                tracing::warn!("base indisponible : {error}");
                Self::unavailable()
            }
            // Valeur que PostgreSQL ne sait pas représenter.
            [b'2', b'2', ..] => Self::invalid(Vec::new()),
            _ => Self::internal(&error),
        }
    }
}
