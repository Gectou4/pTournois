use thiserror::Error;

/// Refus d'une opération. L'état du moteur n'a pas changé.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum EngineError {
    #[error("configuration invalide")]
    InvalidConfig,
    #[error("pas assez de participants")]
    NotEnoughEntries,
    #[error("rencontre pas prête")]
    MatchNotReady,
    #[error("résultat invalide")]
    InvalidResult,
    #[error("nul interdit")]
    DrawNotAllowed,
    #[error("une rencontre suivante a commencé")]
    DownstreamStarted,
    #[error("tour en cours")]
    RoundNotComplete,
    #[error("étape terminée")]
    StageComplete,
    #[error("étape non terminée")]
    StageNotComplete,
}

impl EngineError {
    /// Code stable du contrat.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidConfig => "invalid-config",
            Self::NotEnoughEntries => "not-enough-entries",
            Self::MatchNotReady => "match-not-ready",
            Self::InvalidResult => "invalid-result",
            Self::DrawNotAllowed => "draw-not-allowed",
            Self::DownstreamStarted => "downstream-started",
            Self::RoundNotComplete => "round-not-complete",
            Self::StageComplete => "stage-complete",
            Self::StageNotComplete => "stage-not-complete",
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, EngineError>;

pub(crate) const fn ensure(condition: bool, error: EngineError) -> Result<()> {
    if condition { Ok(()) } else { Err(error) }
}
