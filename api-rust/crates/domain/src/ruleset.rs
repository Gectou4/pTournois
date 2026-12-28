use bracket::{Decision, MatchRules, ResultUnit, text_enum};
use serde::Deserialize;

use crate::veto::VetoTurn;
use crate::{MapId, OptionKind};

text_enum!(Structure {
    Duel => "duel",
    Ffa => "ffa",
    ScoreAttack => "score_attack",
});

text_enum!(Confirmation {
    Opponent => "opponent",
    Referee => "referee",
});

text_enum!(
    /// Choix de jeu demandé à chaque manche.
    OptionChoice {
        None => "none",
        Race => "race",
        Hero => "hero",
    }
);

impl OptionChoice {
    #[must_use]
    pub const fn kind(self) -> Option<OptionKind> {
        match self {
            Self::None => None,
            Self::Race => Some(OptionKind::Race),
            Self::Hero => Some(OptionKind::Hero),
        }
    }
}

/// Règles des rencontres d'un tournoi (`domain.md`, § 3), valeurs par défaut comprises.
///
/// Le JSON d'origine reste en base : l'API le rend tel qu'il a été reçu.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Ruleset {
    pub structure: Structure,
    pub roster_size: u32,
    #[serde(default)]
    pub substitutes: u32,
    pub best_of: u32,
    pub decision: Decision,
    pub result_unit: ResultUnit,
    #[serde(default = "no_option")]
    pub option_kind: OptionChoice,
    #[serde(default)]
    pub map_pool: Vec<MapId>,
    #[serde(default)]
    pub veto: Vec<VetoTurn>,
    #[serde(default = "by_opponent")]
    pub confirmation: Confirmation,
    /// Minutes avant validation d'un score sans réponse.
    #[serde(default)]
    pub auto_confirm_after: Option<u32>,
    #[serde(default)]
    pub evidence_required: bool,
}

const fn no_option() -> OptionChoice {
    OptionChoice::None
}

const fn by_opponent() -> Confirmation {
    Confirmation::Opponent
}

impl Ruleset {
    #[must_use]
    pub const fn rules(&self) -> MatchRules {
        MatchRules { decision: self.decision, unit: self.result_unit, best_of: self.best_of }
    }
}
