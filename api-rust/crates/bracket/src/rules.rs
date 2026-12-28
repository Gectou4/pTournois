use crate::text_enum;

text_enum!(
    /// Ce qui désigne le vainqueur d'un duel (`domain.md`, § 3).
    Decision {
        Games => "games",
        Aggregate => "aggregate",
        GamesThenAggregate => "games_then_aggregate",
    }
);

text_enum!(ResultUnit {
    Score => "score",
    Time => "time",
    Placement => "placement",
});

impl ResultUnit {
    #[must_use]
    pub const fn lowest_wins(self) -> bool {
        matches!(self, Self::Time | Self::Placement)
    }
}

/// Partie du ruleset qui concerne le moteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchRules {
    pub decision: Decision,
    pub unit: ResultUnit,
    pub best_of: u32,
}
