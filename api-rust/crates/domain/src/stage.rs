use bracket::text_enum;

text_enum!(StageState {
    Pending => "pending",
    Ready => "ready",
    Running => "running",
    Completed => "completed",
});

text_enum!(MatchState {
    Pending => "pending",
    Ready => "ready",
    Live => "live",
    Reported => "reported",
    Disputed => "disputed",
    Completed => "completed",
    Cancelled => "cancelled",
});

text_enum!(SlotResult {
    Win => "win",
    Loss => "loss",
    Draw => "draw",
});

text_enum!(SourceType {
    Seed => "seed",
    Winner => "winner",
    Loser => "loser",
    Entry => "entry",
    Empty => "empty",
});

text_enum!(ChallengeState {
    Proposed => "proposed",
    Accepted => "accepted",
    Declined => "declined",
    Expired => "expired",
    Cancelled => "cancelled",
});

impl StageState {
    /// Transitions demandées par un organisateur ; `running` vient aussi de la première rencontre.
    #[must_use]
    pub const fn allows(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Pending, Self::Ready)
                | (Self::Ready, Self::Pending | Self::Completed)
                | (Self::Running, Self::Completed)
                | (Self::Completed, Self::Running)
        )
    }
}

impl MatchState {
    /// Commencée et pas encore terminée.
    #[must_use]
    pub const fn is_underway(self) -> bool {
        matches!(self, Self::Live | Self::Reported | Self::Disputed)
    }

    /// Prête pour le moteur, qui ne connaît pas les états intermédiaires.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Ready) || self.is_underway()
    }
}
