//! API HTTP de pTournois.
//!
//! Le contrat (`contract/openapi.yaml`) donne les chemins, les droits d'accès et la forme des
//! entrées ; `routes` associe chaque opération à sa fonction, et `store` fait le reste.

mod call;
mod commands;
mod contract;
mod handlers;
mod problem;
mod reply;
mod routes;
mod secrets;
mod settings;

use std::error::Error;
use std::io::IsTerminal as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;

use sqlx::PgPool;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use crate::contract::Contract;
use crate::secrets::Passwords;
use crate::settings::Settings;

const USAGE: &str = "Usage : ptournois [serve | grant-role <courriel> [rôle] | password-reset <courriel> | healthcheck]";

/// Ce que partagent toutes les requêtes.
#[derive(Debug)]
pub struct App {
    pub db: PgPool,
    pub settings: Settings,
    pub passwords: Passwords,
    pub contract: Contract,
}

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let done = match arguments[..] {
        [] | ["serve"] => serve().await,
        ["grant-role", email] => commands::grant_role(email, "admin").await,
        ["grant-role", email, role] => commands::grant_role(email, role).await,
        ["password-reset", email] => commands::password_reset(email).await,
        ["healthcheck"] => commands::healthcheck().await,
        _ => Err(USAGE.into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve() -> Result<(), Box<dyn Error>> {
    let settings = Settings::read()?;
    let port = settings.port;
    let contract = Contract::load()?;
    let app = App { db: store::connect(&settings.database_url)?, settings, passwords: Passwords::new(), contract };
    let router = routes::router(Arc::new(app))?;
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await?;
    tracing::info!("à l'écoute sur le port {port}");
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).with_graceful_shutdown(stopped()).await?;
    Ok(())
}

/// Attend Ctrl+C ou, dans un conteneur, `SIGTERM`.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminated) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminated.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    drop(tokio::signal::ctrl_c().await);
}
