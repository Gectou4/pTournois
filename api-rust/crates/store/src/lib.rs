//! Accès à PostgreSQL et déroulement des tournois.
//!
//! Le schéma vient de `contract/db/migrations` (ADR 0004) : cette crate n'en a aucune migration.
//! Une fonction qui écrit dans un tournoi demande un [`Locked`], que seule la lecture
//! de la ligne avec `FOR UPDATE` donne : deux écritures concurrentes ne se croisent pas.

pub mod accounts;
mod board;
pub mod challenges;
pub mod competition;
mod deadlines;
pub mod entries;
mod error;
pub mod games;
pub mod invitations;
mod ladder;
pub mod matches;
mod page;
pub mod passwords;
pub mod players;
pub mod presets;
pub mod sessions;
pub mod stages;
pub mod standings;
pub mod teams;
pub mod tournaments;

#[cfg(test)]
mod rules;
#[cfg(test)]
mod vectors;

use std::ops::Deref;
use std::time::Duration;

pub use error::{Error, Result};
pub use page::{Page, Paging};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use uuid::Uuid;

/// Connexions ouvertes au plus tôt à la première requête : l'API démarre même sans base.
pub fn connect(url: &str) -> Result<PgPool, sqlx::Error> {
    let options: PgConnectOptions = url.parse()?;
    Ok(PgPoolOptions::new().max_connections(20).acquire_timeout(Duration::from_secs(3)).connect_lazy_with(options))
}

/// Identifiant neuf, trié par date de création.
pub(crate) fn fresh<T: From<Uuid>>() -> T {
    Uuid::now_v7().into()
}

/// Ligne lue avec `FOR UPDATE` : elle ne change plus jusqu'à la fin de la transaction.
///
/// Seule cette crate en crée, et les écritures en demandent une.
#[derive(Debug)]
pub struct Locked<T>(pub(crate) T);

impl<T> Deref for Locked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

/// Garde la différence entre un champ absent et un champ `null` (RFC 7396).
pub(crate) fn nullable<'de, D, T>(deserializer: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}
