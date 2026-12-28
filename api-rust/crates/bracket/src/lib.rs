//! Moteur de formats de pTournois (`contract/formats/`).
//!
//! Il est pur : ni horloge, ni base, ni hasard (ADR 0001). Un participant y est désigné par son
//! [`Seed`] ; l'appelant garde la correspondance avec ses propres identifiants.
//!
//! [`Stage`] couvre poules, arbres, suisse et FFA. [`Ladder`] est à part : ses rencontres viennent
//! des défis et son classement dépend d'une date reçue en paramètre.

mod board;
mod config;
mod double_elimination;
mod elimination;
mod encounter;
mod error;
mod ffa;
mod ladder;
mod league;
mod pairing;
mod qualification;
mod ranking;
mod round_robin;
mod rules;
mod score;
pub mod seeding;
mod stage;
mod standing;
mod swiss;
mod text;

pub use config::{
    BestOfOverride, Bracket, DoubleEliminationConfig, FfaConfig, FfaRound, FirstRound, GrandFinal, LadderConfig, OnWithdrawal,
    Points, RatingSystem, RoundRobinConfig, SingleEliminationConfig, StageConfig, StageType, SwissConfig,
};
pub use encounter::{Encounter, GroupKind, Key, Occupant, Outcome, Slot, Source, State};
pub use error::EngineError;
pub use ladder::{Duel, Ladder, LadderRow, LadderStanding, elo_delta};
pub use qualification::Qualification;
pub use ranking::Criterion;
pub use rules::{Decision, MatchRules, ResultUnit};
pub use score::{MatchResult, Score};
pub use seeding::Seed;
pub use stage::{Snapshot, SnapshotError, Stage};
pub use standing::{EntryStatus, GroupStanding, Row, Stats};
