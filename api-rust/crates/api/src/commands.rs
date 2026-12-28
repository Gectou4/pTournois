//! Commandes d'administration, à lancer dans le conteneur.

use std::error::Error;

use domain::GlobalRole;
use store::{accounts, passwords};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use crate::{secrets, settings};

/// Durée d'un code de réinitialisation, en heures.
const HOURS: i32 = 24;

pub async fn grant_role(email: &str, role: &str) -> Result<(), Box<dyn Error>> {
    let role: GlobalRole = role.parse().map_err(|_| "Rôles possibles : admin, tournament_admin, community_manager.")?;
    let db = store::connect(&settings::database_url()?)?;
    if !accounts::grant(&mut *db.acquire().await?, email, role).await? {
        return Err("Aucun compte n'a ce courriel.".into());
    }
    println!("Rôle attribué.");
    Ok(())
}

/// Affiche un code à transmettre : l'API n'envoie pas de courriel (ADR 0009).
pub async fn password_reset(email: &str) -> Result<(), Box<dyn Error>> {
    let mut tx = store::connect(&settings::database_url()?)?.begin().await?;
    let account = accounts::active_by_email(&mut tx, email).await?.ok_or("Aucun compte actif n'a ce courriel.")?;
    let secret = secrets::secret();
    passwords::create_reset(&mut tx, account, &secrets::digest(&secret), HOURS).await?;
    tx.commit().await?;
    println!("{secret}");
    Ok(())
}

/// Sonde de Docker : l'image n'a ni shell ni `curl`.
pub async fn healthcheck() -> Result<(), Box<dyn Error>> {
    let mut stream = TcpStream::connect(("127.0.0.1", settings::port()?)).await?;
    stream.write_all(b"GET /v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await?;
    if answer.starts_with("HTTP/1.1 200 ") { Ok(()) } else { Err(answer.lines().next().unwrap_or("Aucune réponse.").into()) }
}
