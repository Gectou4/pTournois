use bracket::{EngineError, SnapshotError};
use domain::{ConflictCode, Refusal};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// L'opération est refusée : à montrer à l'appelant.
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Sql(#[from] sqlx::Error),
    /// La base contient ce qu'elle ne devrait pas contenir.
    #[error("donnée incohérente : {0}")]
    Corrupt(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<ConflictCode> for Error {
    fn from(code: ConflictCode) -> Self {
        Self::Refused(code.into())
    }
}

impl From<EngineError> for Error {
    fn from(error: EngineError) -> Self {
        Self::Refused(error.into())
    }
}

impl From<SnapshotError> for Error {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::Engine(error) => error.into(),
            other => Self::Corrupt(other.to_string()),
        }
    }
}

impl Error {
    pub(crate) fn corrupt(error: impl ToString) -> Self {
        Self::Corrupt(error.to_string())
    }
}

/// Une ligne attendue par l'appelant : son absence est un `404`.
pub(crate) fn found<T>(row: Option<T>) -> Result<T> {
    row.ok_or(Error::Refused(Refusal::NotFound))
}
