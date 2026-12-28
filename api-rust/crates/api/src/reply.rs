use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::problem::Problem;

/// Réponse réussie du contrat.
#[derive(Debug)]
pub struct Reply(Response);

#[derive(Serialize)]
struct Items<T> {
    items: Vec<T>,
}

impl Reply {
    pub fn ok(data: impl Serialize) -> Self {
        Self((StatusCode::OK, Json(data)).into_response())
    }

    pub fn items<T: Serialize>(items: Vec<T>) -> Self {
        Self::ok(Items { items })
    }

    pub fn none() -> Self {
        Self(StatusCode::NO_CONTENT.into_response())
    }

    pub fn status(mut self, status: StatusCode) -> Self {
        *self.0.status_mut() = status;
        self
    }

    pub fn created(self) -> Self {
        self.status(StatusCode::CREATED)
    }

    /// Adresse de la ressource créée.
    pub fn at(self, collection: &str, id: impl std::fmt::Display) -> Result<Self, Problem> {
        self.with(header::LOCATION, &format!("/v1/{collection}/{id}"))
    }

    pub fn version(self, version: i32) -> Result<Self, Problem> {
        self.with(header::ETAG, &format!("\"{version}\""))
    }

    pub fn with(mut self, name: header::HeaderName, value: &str) -> Result<Self, Problem> {
        let value = HeaderValue::from_str(value).map_err(|error| Problem::internal(&error))?;
        self.0.headers_mut().insert(name, value);
        Ok(self)
    }
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        self.0
    }
}
