//! Cohérence d'une suite d'étapes, au-delà de la forme que décrit le contrat.

use bracket::{EngineError, Qualification, StageConfig, StageType};
use serde::Deserialize;
use serde_json::Value;

use crate::{Refusal, Ruleset, Structure};

/// Étape demandée. `config` et `qualification` gardent leur JSON : l'API les rend tels quels.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StageSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub stage_type: StageType,
    #[serde(default = "empty")]
    pub config: Value,
    /// Une règle vide ne qualifie personne : elle vaut une absence.
    #[serde(default, deserialize_with = "non_empty")]
    pub qualification: Option<Value>,
}

fn non_empty<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.filter(|value| value.as_object().is_none_or(|rule| !rule.is_empty())))
}

fn empty() -> Value {
    Value::Object(serde_json::Map::new())
}

/// Contrôle toute la suite : seule la dernière étape ne qualifie personne.
pub fn check_stages<'a>(stages: impl ExactSizeIterator<Item = &'a StageSpec>, ruleset: &Ruleset) -> Result<(), Refusal> {
    let last = stages.len();
    for (i, stage) in stages.enumerate() {
        let pointer = format!("/stages/{i}");
        check_stage(stage, ruleset, &pointer)?;
        match (i + 1 == last, &stage.qualification) {
            (true, Some(_)) => {
                return Err(Refusal::field(format!("{pointer}/qualification"), "La dernière étape ne qualifie personne."));
            }
            (false, None) => {
                return Err(Refusal::field(
                    format!("{pointer}/qualification"),
                    "Règle de qualification obligatoire avant une autre étape.",
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Contrôle une étape seule ; `pointer` la situe dans le corps reçu.
pub fn check_stage(stage: &StageSpec, ruleset: &Ruleset, pointer: &str) -> Result<(), Refusal> {
    let config = StageConfig::parse(stage.stage_type, &stage.config)?;
    config.check(ruleset.rules())?;
    if (ruleset.structure != Structure::Duel) != (stage.stage_type == StageType::FfaPoints) {
        return Err(Refusal::field(format!("{pointer}/type"), "Format incompatible avec la structure des rencontres."));
    }
    let Some(rule) = &stage.qualification else { return Ok(()) };
    let rule = Qualification::deserialize(rule).map_err(|_| EngineError::InvalidConfig)?;
    let refuse = |name: &str, detail: &'static str| Err(Refusal::field(format!("{pointer}/qualification/{name}"), detail));
    if rule.all_advanced && !matches!(&config, StageConfig::Swiss(swiss) if swiss.wins_to_advance.is_some()) {
        return refuse("all_advanced", "Réservé à un suisse avec seuils.");
    }
    match &config {
        StageConfig::RoundRobin(pools) if rule.best_next > pools.groups => {
            refuse("best_next", "Pas plus que le nombre de poules.")
        }
        StageConfig::RoundRobin(_) => Ok(()),
        _ if rule.best_next > 0 => refuse("best_next", "Réservé aux poules."),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{StageSpec, check_stages};
    use crate::{Refusal, Ruleset};

    fn pointer(stages: Value) -> Option<String> {
        let ruleset: Ruleset = serde_json::from_value(
            json!({"structure": "duel", "roster_size": 1, "best_of": 1, "decision": "games", "result_unit": "score"}),
        )
        .unwrap();
        let stages: Vec<StageSpec> = serde_json::from_value(stages).unwrap();
        match check_stages(stages.iter(), &ruleset) {
            Err(Refusal::Field { pointer, .. }) => Some(pointer),
            other => other.err().map(|refusal| refusal.to_string()),
        }
    }

    #[test]
    fn only_the_last_stage_qualifies_nobody() {
        let pools =
            |rule: Value| json!({"name": "Poules", "type": "round_robin", "config": {"groups": 2}, "qualification": rule});
        let tree = json!({"name": "Arbre", "type": "single_elimination"});
        assert_eq!(pointer(json!([pools(json!({"per_group": 2})), tree])), None);
        assert_eq!(pointer(json!([pools(Value::Null), tree])).unwrap(), "/stages/0/qualification");
        assert_eq!(pointer(json!([pools(json!({"per_group": 2}))])).unwrap(), "/stages/0/qualification");
        assert_eq!(
            pointer(json!([pools(json!({"per_group": 1, "best_next": 3})), tree])).unwrap(),
            "/stages/0/qualification/best_next"
        );
        assert_eq!(pointer(json!([pools(json!({"all_advanced": true})), tree])).unwrap(), "/stages/0/qualification/all_advanced");
    }

    #[test]
    fn structure_and_format_must_agree() {
        let ffa =
            json!({"name": "Heats", "type": "ffa_points", "config": {"heat_size": 4, "points_table": [3, 1], "rounds": [{}]}});
        assert_eq!(pointer(json!([ffa])).unwrap(), "/stages/0/type");
    }
}
