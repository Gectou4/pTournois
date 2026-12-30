use std::borrow::Cow;

use bracket::{EngineError, text_enum};
use thiserror::Error;

text_enum!(
    /// État incompatible avec l'opération demandée (`409`).
    ConflictCode {
        AlreadyExists => "already-exists",
        InvalidTransition => "invalid-transition",
        TournamentLocked => "tournament-locked",
        StageLocked => "stage-locked",
        RegistrationClosed => "registration-closed",
        PlayerAlreadyEntered => "player-already-entered",
        NotEnoughEntries => "not-enough-entries",
        MatchNotReady => "match-not-ready",
        DownstreamStarted => "downstream-started",
        StageNotComplete => "stage-not-complete",
        StageComplete => "stage-complete",
        NotYourTurn => "not-your-turn",
        ChallengeAlreadyOpen => "challenge-already-open",
        ChallengeLimitReached => "challenge-limit-reached",
        RatingGapTooLarge => "rating-gap-too-large",
        RematchTooSoon => "rematch-too-soon",
        OwnerCannotLeave => "owner-cannot-leave",
        InvitationRequired => "invitation-required",
    }
);

/// Refus d'une opération, à montrer tel quel à l'appelant.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    /// Absente, ou invisible pour l'appelant.
    #[error("ressource absente")]
    NotFound,
    #[error("droits insuffisants")]
    Forbidden,
    #[error("{code}")]
    Conflict { code: ConflictCode, detail: Option<Cow<'static, str>> },
    /// Valeur refusée ; `pointer` est un JSON Pointer dans le corps ou `/<paramètre>`.
    #[error("{pointer} : {detail}")]
    Field { pointer: String, detail: Cow<'static, str> },
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl Refusal {
    #[must_use]
    pub fn field(pointer: impl Into<String>, detail: impl Into<Cow<'static, str>>) -> Self {
        Self::Field { pointer: pointer.into(), detail: detail.into() }
    }
}

impl From<ConflictCode> for Refusal {
    fn from(code: ConflictCode) -> Self {
        Self::Conflict { code, detail: None }
    }
}

impl ConflictCode {
    #[must_use]
    pub fn because(self, detail: impl Into<Cow<'static, str>>) -> Refusal {
        Refusal::Conflict { code: self, detail: Some(detail.into()) }
    }
}
