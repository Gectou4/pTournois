use std::collections::BTreeMap;

use bracket::text_enum;

use crate::PlayerId;

text_enum!(Participation {
    Solo => "solo",
    Team => "team",
    Coop => "coop",
});

text_enum!(EntryState {
    Pending => "pending",
    Accepted => "accepted",
    Waitlisted => "waitlisted",
    Rejected => "rejected",
    CheckedIn => "checked_in",
    Active => "active",
    Eliminated => "eliminated",
    Finished => "finished",
    Withdrawn => "withdrawn",
    Disqualified => "disqualified",
});

text_enum!(RosterRole {
    Starter => "starter",
    Substitute => "substitute",
});

text_enum!(TeamRole {
    Captain => "captain",
    Member => "member",
    Substitute => "substitute",
});

/// Rôle de chaque joueur d'un participant.
pub type Roster = BTreeMap<PlayerId, RosterRole>;

impl Participation {
    /// Champ du corps qui désigne le participant.
    #[must_use]
    pub const fn subject(self) -> &'static str {
        match self {
            Self::Solo => "/player_id",
            Self::Team => "/team_id",
            Self::Coop => "/display_name",
        }
    }
}

impl EntryState {
    /// Transitions demandées par un appelant (`domain.md`, § 5.2) ; les autres viennent du déroulement.
    #[must_use]
    pub const fn allows(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Pending, Self::Accepted | Self::Waitlisted | Self::Rejected | Self::Withdrawn)
                | (Self::Waitlisted, Self::Accepted | Self::Withdrawn)
                | (Self::Accepted, Self::CheckedIn | Self::Withdrawn)
                | (Self::CheckedIn, Self::Withdrawn)
                | (Self::Active, Self::Withdrawn | Self::Disqualified)
                | (Self::Disqualified, Self::Active)
        )
    }

    /// Engagé dans les étapes : son retrait crée des forfaits.
    #[must_use]
    pub const fn is_playing(self) -> bool {
        matches!(self, Self::Active | Self::Disqualified)
    }

    /// Ne joue plus, et son roster ne change plus.
    #[must_use]
    pub const fn is_out(self) -> bool {
        matches!(self, Self::Rejected | Self::Withdrawn | Self::Disqualified)
    }
}
