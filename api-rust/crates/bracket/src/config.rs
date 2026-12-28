//! Configuration des étapes : lecture, valeurs par défaut et contrôles qui ne dépendent pas de l'effectif.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::encounter::GroupKind;
use crate::error::{EngineError, Result, ensure};
use crate::ranking::Criterion;
use crate::rules::{Decision, MatchRules};
use crate::text_enum;

text_enum!(StageType {
    RoundRobin => "round_robin",
    SingleElimination => "single_elimination",
    DoubleElimination => "double_elimination",
    Swiss => "swiss",
    FfaPoints => "ffa_points",
    Ladder => "ladder",
});

text_enum!(OnWithdrawal {
    ForfeitRemaining => "forfeit_remaining",
    VoidAll => "void_all",
});

text_enum!(GrandFinal {
    Single => "single",
    Reset => "reset",
});

text_enum!(FirstRound {
    Slide => "slide",
    Fold => "fold",
});

text_enum!(
    /// Partie d'un arbre visée par un nombre de manches particulier.
    Bracket {
        Winners => "winners",
        Losers => "losers",
        Final => "final",
        ThirdPlace => "third_place",
    }
);

impl Bracket {
    pub(crate) const fn kind(self) -> GroupKind {
        match self {
            Self::Winners => GroupKind::Winners,
            Self::Losers => GroupKind::Losers,
            Self::Final => GroupKind::Final,
            Self::ThirdPlace => GroupKind::ThirdPlace,
        }
    }
}

/// Barème d'une étape où tout le monde marque des points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Points {
    pub win: i64,
    pub draw: i64,
    pub loss: i64,
    pub forfeit: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BestOfOverride {
    pub bracket: Bracket,
    /// 1 : dernier tour. Absent : tous les tours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds_from_end: Option<u32>,
    pub best_of: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoundRobinConfig {
    pub groups: u32,
    pub legs: u32,
    /// Celui du ruleset quand il est absent ; pareil pour les autres formats.
    pub best_of: Option<u32>,
    pub points: Points,
    pub tie_breakers: Vec<Criterion>,
    pub on_withdrawal: OnWithdrawal,
}

impl Default for RoundRobinConfig {
    fn default() -> Self {
        use Criterion::{GameDiff, HeadToHead, Points as Total, ScoreDiff, Wins};
        Self {
            groups: 1,
            legs: 1,
            best_of: None,
            points: Points { win: 3, draw: 1, loss: 0, forfeit: 0 },
            tie_breakers: vec![Total, HeadToHead, GameDiff, ScoreDiff, Wins],
            on_withdrawal: OnWithdrawal::ForfeitRemaining,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SingleEliminationConfig {
    pub best_of: Option<u32>,
    pub best_of_overrides: Vec<BestOfOverride>,
    pub third_place_match: bool,
    /// Nombre de participants encore en lice quand l'arbre s'arrête.
    pub stop_at: u32,
}

impl Default for SingleEliminationConfig {
    fn default() -> Self {
        Self { best_of: None, best_of_overrides: Vec::new(), third_place_match: false, stop_at: 1 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DoubleEliminationConfig {
    pub best_of: Option<u32>,
    pub best_of_overrides: Vec<BestOfOverride>,
    pub grand_final: GrandFinal,
    /// Premier tour du tableau principal dont les perdants sont repêchés.
    pub losers_from_round: u32,
}

impl Default for DoubleEliminationConfig {
    fn default() -> Self {
        Self { best_of: None, best_of_overrides: Vec::new(), grand_final: GrandFinal::Single, losers_from_round: 1 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SwissConfig {
    /// Déduit de l'effectif quand il est absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wins_to_advance: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub losses_to_eliminate: Option<u32>,
    pub first_round: FirstRound,
    pub points: Points,
    pub best_of: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_of_decisive: Option<u32>,
    pub tie_breakers: Vec<Criterion>,
}

impl Default for SwissConfig {
    fn default() -> Self {
        use Criterion::{Buchholz, GameDiff, HeadToHead, Losses, Points as Total, ScoreDiff};
        Self {
            rounds: None,
            wins_to_advance: None,
            losses_to_eliminate: None,
            first_round: FirstRound::Slide,
            points: Points { win: 2, draw: 1, loss: 0, forfeit: 0 },
            best_of: None,
            best_of_decisive: None,
            tie_breakers: vec![Total, Losses, Buchholz, HeadToHead, GameDiff, ScoreDiff],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FfaConfig {
    pub heat_size: u32,
    pub points_table: Vec<i64>,
    #[serde(default)]
    pub carry_points: bool,
    #[serde(default = "ffa_tie_breakers")]
    pub tie_breakers: Vec<Criterion>,
    pub rounds: Vec<FfaRound>,
}

fn ffa_tie_breakers() -> Vec<Criterion> {
    FFA_CRITERIA.to_vec()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FfaRound {
    pub games: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heat_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advance_per_heat: Option<u32>,
    pub best_next: u32,
}

impl Default for FfaRound {
    fn default() -> Self {
        Self { games: 1, heat_size: None, advance_per_heat: None, best_next: 0 }
    }
}

/// Une limite absente prend sa valeur par défaut ; `null` la désactive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LadderConfig {
    pub rating_system: RatingSystem,
    pub initial_rating: i64,
    pub k_factor: i64,
    pub max_diff: i64,
    pub max_open_challenges: Option<u32>,
    pub max_rating_gap: Option<u32>,
    pub challenge_expiry_hours: Option<u32>,
    pub rematch_cooldown_hours: Option<u32>,
    pub inactivity_days: Option<u32>,
}

text_enum!(RatingSystem { Elo => "elo" });

impl Default for LadderConfig {
    fn default() -> Self {
        Self {
            rating_system: RatingSystem::Elo,
            initial_rating: 1000,
            k_factor: 32,
            max_diff: 400,
            max_open_challenges: Some(3),
            max_rating_gap: None,
            challenge_expiry_hours: Some(72),
            rematch_cooldown_hours: Some(24),
            inactivity_days: Some(30),
        }
    }
}

const ROUND_ROBIN_CRITERIA: &[Criterion] = &[
    Criterion::Points,
    Criterion::HeadToHead,
    Criterion::GameDiff,
    Criterion::ScoreDiff,
    Criterion::ScoreFor,
    Criterion::Wins,
    Criterion::Losses,
];
const SWISS_CRITERIA: &[Criterion] = &[
    Criterion::Points,
    Criterion::Losses,
    Criterion::Buchholz,
    Criterion::HeadToHead,
    Criterion::GameDiff,
    Criterion::ScoreDiff,
    Criterion::ScoreFor,
    Criterion::Wins,
];
const FFA_CRITERIA: &[Criterion] = &[Criterion::Points, Criterion::Countback, Criterion::LastGame];

/// Configuration d'une étape, valeurs par défaut comprises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageConfig {
    RoundRobin(RoundRobinConfig),
    SingleElimination(SingleEliminationConfig),
    DoubleElimination(DoubleEliminationConfig),
    Swiss(SwissConfig),
    FfaPoints(FfaConfig),
    Ladder(LadderConfig),
}

impl StageConfig {
    /// Lit une configuration JSON. Une valeur de mauvais type est une configuration invalide.
    pub fn parse(stage_type: StageType, config: &Value) -> Result<Self> {
        fn read<T: DeserializeOwned>(config: &Value) -> Result<T> {
            let empty = Value::Object(Map::new());
            T::deserialize(if config.is_null() { &empty } else { config }).map_err(|_| EngineError::InvalidConfig)
        }
        let config = match stage_type {
            StageType::RoundRobin => Self::RoundRobin(read(config)?),
            StageType::SingleElimination => Self::SingleElimination(read(config)?),
            StageType::DoubleElimination => Self::DoubleElimination(read(config)?),
            StageType::Swiss => Self::Swiss(read(config)?),
            StageType::FfaPoints => Self::FfaPoints(read(config)?),
            StageType::Ladder => Self::Ladder(read(config)?),
        };
        ensure(config.is_consistent(), EngineError::InvalidConfig)?;
        Ok(config)
    }

    #[must_use]
    pub const fn stage_type(&self) -> StageType {
        match self {
            Self::RoundRobin(_) => StageType::RoundRobin,
            Self::SingleElimination(_) => StageType::SingleElimination,
            Self::DoubleElimination(_) => StageType::DoubleElimination,
            Self::Swiss(_) => StageType::Swiss,
            Self::FfaPoints(_) => StageType::FfaPoints,
            Self::Ladder(_) => StageType::Ladder,
        }
    }

    fn is_consistent(&self) -> bool {
        let allowed = |used: &[Criterion], allowed: &[Criterion]| used.iter().all(|criterion| allowed.contains(criterion));
        let overrides = |list: &[BestOfOverride]| list.iter().all(|item| item.best_of >= 1);
        match self {
            Self::RoundRobin(config) => {
                config.groups >= 1
                    && matches!(config.legs, 1 | 2)
                    && config.best_of != Some(0)
                    && allowed(&config.tie_breakers, ROUND_ROBIN_CRITERIA)
            }
            Self::SingleElimination(config) => {
                config.stop_at.is_power_of_two()
                    && !(config.third_place_match && config.stop_at != 1)
                    && config.best_of != Some(0)
                    && overrides(&config.best_of_overrides)
            }
            Self::DoubleElimination(config) => {
                config.losers_from_round >= 1 && config.best_of != Some(0) && overrides(&config.best_of_overrides)
            }
            Self::Swiss(config) => {
                config.wins_to_advance.is_some() == config.losses_to_eliminate.is_some()
                    && ![
                        config.wins_to_advance,
                        config.losses_to_eliminate,
                        config.rounds,
                        config.best_of,
                        config.best_of_decisive,
                    ]
                    .contains(&Some(0))
                    && allowed(&config.tie_breakers, SWISS_CRITERIA)
            }
            Self::FfaPoints(config) => {
                allowed(&config.tie_breakers, FFA_CRITERIA)
                    && config.points_table.is_sorted_by(|a, b| a >= b)
                    && config.rounds_are_consistent()
            }
            Self::Ladder(config) => config.inactivity_days != Some(0),
        }
    }

    /// Contrôle la configuration avec le ruleset du tournoi, sans connaître l'effectif.
    pub fn check(&self, rules: MatchRules) -> Result<()> {
        let default = |best_of: Option<u32>| best_of.unwrap_or(rules.best_of);
        // Sans nul possible, une série au nombre de manches pair peut rester sans vainqueur.
        let all_odd = match self {
            Self::SingleElimination(SingleEliminationConfig { best_of, best_of_overrides, .. })
            | Self::DoubleElimination(DoubleEliminationConfig { best_of, best_of_overrides, .. }) => {
                rules.decision != Decision::Games
                    || (default(*best_of) % 2 == 1 && best_of_overrides.iter().all(|item| item.best_of % 2 == 1))
            }
            Self::Swiss(config) if config.wins_to_advance.is_some() => {
                let best_of = default(config.best_of);
                best_of % 2 == 1 && config.best_of_decisive.unwrap_or(best_of) % 2 == 1
            }
            Self::RoundRobin(_) | Self::Swiss(_) | Self::FfaPoints(_) | Self::Ladder(_) => true,
        };
        ensure(all_odd, EngineError::InvalidConfig)
    }

    /// Configuration complète, telle que l'API la présente.
    #[must_use]
    pub fn completed(&self, rules: MatchRules) -> Value {
        let mut config = self.clone();
        match &mut config {
            Self::RoundRobin(RoundRobinConfig { best_of, .. })
            | Self::SingleElimination(SingleEliminationConfig { best_of, .. })
            | Self::DoubleElimination(DoubleEliminationConfig { best_of, .. }) => {
                best_of.get_or_insert(rules.best_of);
            }
            Self::Swiss(swiss) => {
                let best_of = *swiss.best_of.get_or_insert(rules.best_of);
                if swiss.wins_to_advance.is_some() {
                    swiss.best_of_decisive.get_or_insert(best_of);
                }
            }
            Self::FfaPoints(_) | Self::Ladder(_) => {}
        }
        let value = match &config {
            Self::RoundRobin(config) => serde_json::to_value(config),
            Self::SingleElimination(config) => serde_json::to_value(config),
            Self::DoubleElimination(config) => serde_json::to_value(config),
            Self::Swiss(config) => serde_json::to_value(config),
            Self::FfaPoints(config) => serde_json::to_value(config),
            Self::Ladder(config) => serde_json::to_value(config),
        };
        // Des structures sans clé dynamique ni nombre flottant s'écrivent toujours.
        value.unwrap_or_default()
    }
}

impl FfaConfig {
    pub(crate) fn heat_size(&self, round: &FfaRound) -> u32 {
        round.heat_size.unwrap_or(self.heat_size)
    }

    fn rounds_are_consistent(&self) -> bool {
        let Some((last, others)) = self.rounds.split_last() else {
            return false;
        };
        self.rounds.iter().all(|round| round.games >= 1 && self.heat_size(round) >= 2)
            && last.advance_per_heat.is_none()
            && last.best_next == 0
            && others
                .iter()
                .all(|round| round.advance_per_heat.is_some_and(|advance| advance >= 1 && advance < self.heat_size(round)))
    }
}
