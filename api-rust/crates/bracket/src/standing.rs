use serde::{Deserialize, Serialize};

use crate::seeding::Seed;
use crate::text_enum;

text_enum!(EntryStatus {
    Active => "active",
    Advanced => "advanced",
    Eliminated => "eliminated",
    Withdrawn => "withdrawn",
});

/// Statistiques d'une ligne ; celles sans objet pour le format sont absentes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heat_rank: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wins: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draws: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub losses: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_diff: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score_diff: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buchholz: Option<i64>,
}

/// Ligne de classement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub rank: u32,
    pub seed: Seed,
    /// Statut calculé par le format lui-même (suisse).
    pub status: Option<EntryStatus>,
    /// Palier partagé, pour les arbres : première et dernière place possibles.
    pub placement: Option<(u32, u32)>,
    pub stats: Stats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupStanding {
    pub group: u32,
    pub rows: Vec<Row>,
}
