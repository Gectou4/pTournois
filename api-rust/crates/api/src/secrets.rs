//! Mots de passe et secrets (ADR 0007 et 0009).

use argon2::{Argon2, Params, PasswordHasher as _, PasswordVerifier as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest as _, Sha256};
use store::passwords::{Algorithm, Credentials};
use tokio::sync::Semaphore;

use crate::problem::Problem;

/// Réglages de `password_hash()` en PHP : les empreintes valent pour les trois API.
const PREFIX: &str = "$argon2id$v=19$m=65536,t=4,p=1$";
const MEMORY: u32 = 65_536;
const PASSES: u32 = 4;
/// Vérifiée quand le compte n'existe pas, pour que la réponse prenne le même temps.
const DUMMY: &str = "$argon2id$v=19$m=65536,t=4,p=1$bHJjL2VQdTloY3pOWkhwZw$d7Jhm2HG+Xc1QKWLErVZpQgOXVeHbN0xdAqxxutaarU";

/// Secret aléatoire de 256 bits, montré une seule fois.
pub fn secret() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

/// Empreinte gardée en base.
pub fn digest(secret: &str) -> Vec<u8> {
    Sha256::digest(secret).to_vec()
}

/// Calcule les empreintes hors des fils d'exécution, quelques-unes à la fois : chacune demande 64 Mio.
#[derive(Debug)]
pub struct Passwords {
    slots: Semaphore,
}

impl Passwords {
    pub fn new() -> Self {
        let threads = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        Self { slots: Semaphore::new(threads.clamp(2, 8)) }
    }

    async fn run<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Result<T, Problem> {
        let _slot = self.slots.acquire().await.map_err(|error| Problem::internal(&error))?;
        tokio::task::spawn_blocking(work).await.map_err(|error| Problem::internal(&error))
    }

    pub async fn hash(&self, password: &str) -> Result<String, Problem> {
        let password = password.to_owned();
        let hash = self.run(move || argon2()?.hash_password(password.as_bytes()).map(|hash| hash.to_string())).await?;
        hash.map_err(|error| Problem::internal(&error))
    }

    /// Compare un mot de passe à celui du compte ; sans compte, prend le même temps et refuse.
    pub async fn matches(&self, known: Option<&Credentials>, password: &str) -> Result<bool, Problem> {
        let (hash, algorithm) = match known.and_then(|known| known.hash.clone().zip(known.algorithm)) {
            Some((hash, algorithm)) => (Some(hash), algorithm),
            None => (None, Algorithm::Argon2id),
        };
        let password = password.to_owned();
        self.run(move || {
            let expected = hash.as_deref().unwrap_or(DUMMY);
            verify(expected, algorithm, &password) && hash.is_some()
        })
        .await
    }
}

/// Une empreinte du legacy, ou aux anciens réglages, est à refaire à la connexion.
pub fn is_outdated(known: &Credentials) -> bool {
    known.algorithm != Some(Algorithm::Argon2id) || known.hash.as_ref().is_none_or(|hash| !hash.starts_with(PREFIX))
}

fn argon2() -> Result<Argon2<'static>, argon2::password_hash::Error> {
    let params = Params::new(MEMORY, PASSES, 1, None)?;
    Ok(Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params))
}

fn verify(hash: &str, algorithm: Algorithm, password: &str) -> bool {
    match algorithm {
        Algorithm::Argon2id => Argon2::default().verify_password(password.as_bytes(), hash).is_ok(),
        Algorithm::Bcrypt => bcrypt::verify(password, hash).unwrap_or(false),
        // Sans le calcul factice, une réponse rapide désignerait un compte jamais migré.
        Algorithm::LegacyMd5 => {
            let is_valid = legacy_md5(password).eq_ignore_ascii_case(hash);
            if !is_valid {
                verify(DUMMY, Algorithm::Argon2id, password);
            }
            is_valid
        }
    }
}

/// `md5(addslashes($mot_de_passe))`, comme phpTournois.
fn legacy_md5(password: &str) -> String {
    let mut escaped = String::with_capacity(password.len());
    for c in password.chars() {
        if matches!(c, '\'' | '"' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    md5::Md5::digest(escaped).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::{Algorithm, DUMMY, Passwords, legacy_md5, verify};

    /// Comptes « ancien » de `contract/conformance/fixtures.sql`.
    #[test]
    fn legacy_hashes_are_read() {
        assert_eq!(legacy_md5("l'ancien mot"), "585709b2ca4e4489fdf2e3e5a9aeffca");
        assert!(verify(DUMMY, Algorithm::Argon2id, "l'ancien mot"));
        assert!(!verify(DUMMY, Algorithm::Argon2id, "autre"));
        let bcrypt = bcrypt::hash("l'ancien mot", 4).unwrap().replacen("$2b$", "$2y$", 1);
        assert!(verify(&bcrypt, Algorithm::Bcrypt, "l'ancien mot"));
    }

    #[tokio::test]
    async fn new_hashes_use_the_shared_settings() {
        let hash = Passwords::new().hash("conformite").await.unwrap();
        assert!(hash.starts_with(super::PREFIX), "{hash}");
        assert!(verify(&hash, Algorithm::Argon2id, "conformite"));
    }
}
