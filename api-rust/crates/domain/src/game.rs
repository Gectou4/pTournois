use bracket::text_enum;
use serde::{Deserialize, Serialize};

use crate::{MapId, OptionId};

text_enum!(OptionKind {
    Race => "race",
    Hero => "hero",
});

/// Manche saisie : une valeur par place, dans l'ordre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    /// Score, millisecondes ou position ; `None` : non classé.
    pub values: Vec<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<MapId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub option_ids: Vec<Option<OptionId>>,
}
