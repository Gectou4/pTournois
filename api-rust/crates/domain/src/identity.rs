use bracket::text_enum;

use crate::{AccountId, PlayerId};

text_enum!(GlobalRole {
    Admin => "admin",
    TournamentAdmin => "tournament_admin",
    CommunityManager => "community_manager",
});

text_enum!(AccountStatus {
    Active => "active",
    Suspended => "suspended",
});

text_enum!(
    /// Rôle sur un tournoi, du plus fort au plus faible : chacun a les droits des suivants.
    StaffRole {
        Owner => "owner",
        Organizer => "organizer",
        Referee => "referee",
    }
);

impl StaffRole {
    #[must_use]
    pub fn covers(self, needed: Self) -> bool {
        self <= needed
    }
}

/// Compte au nom duquel une requête est faite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub account: AccountId,
    pub player: Option<PlayerId>,
    pub role: Option<GlobalRole>,
}

impl Identity {
    /// Un administrateur a tous les rôles globaux.
    #[must_use]
    pub fn is(&self, role: GlobalRole) -> bool {
        self.role.is_some_and(|mine| mine == role || mine == GlobalRole::Admin)
    }
}
