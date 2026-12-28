use std::env;
use std::str::FromStr;

use store::passwords::Limits;

/// Réglages lus dans l'environnement.
#[derive(Clone)]
pub struct Settings {
    pub database_url: String,
    pub port: u16,
    /// Origines qui peuvent écrire avec le cookie de session (ADR 0009).
    pub allowed_origins: Vec<String>,
    pub limits: Limits,
}

impl std::fmt::Debug for Settings {
    /// L'adresse de la base contient son mot de passe.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("port", &self.port)
            .field("allowed_origins", &self.allowed_origins)
            .finish_non_exhaustive()
    }
}

impl Settings {
    pub fn read() -> Result<Self, String> {
        let origins = env::var("ALLOWED_ORIGINS").unwrap_or_default();
        Ok(Self {
            database_url: database_url()?,
            port: port()?,
            allowed_origins: origins.split(',').map(str::trim).filter(|origin| !origin.is_empty()).map(str::to_owned).collect(),
            limits: Limits {
                minutes: 15,
                per_identifier: number("LOGIN_MAX_PER_IDENTIFIER", 10)?,
                per_ip: number("LOGIN_MAX_PER_IP", 100)?,
            },
        })
    }
}

pub fn database_url() -> Result<String, String> {
    env::var("DATABASE_URL").map_err(|_| "DATABASE_URL est obligatoire.".to_owned())
}

pub fn port() -> Result<u16, String> {
    number("PORT", 8080)
}

fn number<T: FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(text) => text.parse().map_err(|_| format!("{name} doit être un nombre.")),
        Err(_) => Ok(default),
    }
}
