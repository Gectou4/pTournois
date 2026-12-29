use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Un type par sorte d'identifiant : passer une équipe à la place d'un joueur ne compile pas.
macro_rules! ids {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        #[cfg_attr(feature = "sqlx", derive(sqlx::Type), sqlx(transparent))]
        pub struct $name(pub Uuid);

        impl From<Uuid> for $name {
            fn from(id: Uuid) -> Self {
                Self(id)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

ids!(
    AccountId,
    ChallengeId,
    EntryId,
    GameId,
    GroupId,
    InvitationId,
    MapId,
    MatchId,
    MemberId,
    OptionId,
    PlayerId,
    PresetId,
    StageId,
    TeamId,
    TokenId,
    TournamentId,
);
