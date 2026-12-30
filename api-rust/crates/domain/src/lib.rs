//! Vocabulaire et règles de pTournois (`contract/domain.md`), sans aucune entrée ni sortie.
//!
//! Chaque identifiant a son type, chaque état son énumération, et chaque refus sa variante de
//! [`Refusal`]. La base et le HTTP sont dans `store` et `api`.

mod checks;
mod entry;
mod game;
mod id;
mod identity;
mod refusal;
mod ruleset;
mod slug;
mod stage;
mod timestamp;
mod tournament;
mod veto;

pub use checks::{StageSpec, check_stage, check_stages};
pub use entry::{EntryState, Participation, Roster, RosterRole, TeamRole};
pub use game::{Game, OptionKind};
pub use id::{
    AccountId, ChallengeId, EntryId, GameId, GroupId, InvitationId, MapId, MatchId, MemberId, OptionId, PlayerId, PresetId,
    StageId, TeamId, TokenId, TournamentId,
};
pub use identity::{AccountStatus, GlobalRole, Identity, StaffRole};
pub use refusal::{ConflictCode, Refusal};
pub use ruleset::{Confirmation, OptionChoice, Ruleset, Structure};
pub use slug::slug;
pub use stage::{ChallengeState, MatchState, SlotResult, SourceType, StageState};
pub use timestamp::Timestamp;
pub use tournament::{RegistrationMode, TournamentState};
pub use veto::{VetoAction, VetoStep, VetoTurn, veto};
