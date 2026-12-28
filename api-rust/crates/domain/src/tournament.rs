use bracket::text_enum;

text_enum!(TournamentState {
    Draft => "draft",
    RegistrationOpen => "registration_open",
    RegistrationClosed => "registration_closed",
    InProgress => "in_progress",
    Completed => "completed",
    Cancelled => "cancelled",
});

text_enum!(RegistrationMode {
    Open => "open",
    Approval => "approval",
    Invite => "invite",
});

impl TournamentState {
    /// Transitions de `domain.md`, § 5.1.
    #[must_use]
    pub const fn allows(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Draft, Self::RegistrationOpen | Self::Cancelled)
                | (Self::RegistrationOpen, Self::RegistrationClosed | Self::Cancelled)
                | (Self::RegistrationClosed, Self::RegistrationOpen | Self::InProgress | Self::Cancelled)
                | (Self::InProgress, Self::Completed | Self::Cancelled)
        )
    }

    /// Le jeu, la participation et le ruleset ne changent plus.
    #[must_use]
    pub const fn has_started(self) -> bool {
        !matches!(self, Self::Draft | Self::RegistrationOpen | Self::RegistrationClosed)
    }

    #[must_use]
    pub const fn is_over(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled)
    }
}
