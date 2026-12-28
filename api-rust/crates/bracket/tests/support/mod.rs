//! Lecture et rejeu des cas de `contract/vectors`, partagés avec les tests de `store`.
#![allow(dead_code, clippy::missing_panics_doc)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bracket::{
    Duel, Encounter, EngineError, GroupKind, GroupStanding, Key, Ladder, MatchResult, MatchRules, Occupant, Qualification, Seed,
    Source, Stage, StageConfig, StageType,
};
use serde_json::{Map, Value, json};

pub fn directory() -> PathBuf {
    std::env::var_os("VECTORS_DIR")
        .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contract/vectors"), PathBuf::from)
}

pub fn load(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub fn files() -> Vec<PathBuf> {
    let folders = std::fs::read_dir(directory()).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_dir());
    let mut files: Vec<PathBuf> = folders
        .flat_map(|folder| std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .collect();
    files.sort();
    files
}

pub struct Case {
    pub config: Value,
    pub stage_type: StageType,
    pub rules: MatchRules,
    pub entries: Vec<String>,
    pub steps: Vec<Value>,
}

impl Case {
    pub fn read(value: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let rules = &value["ruleset"];
        Some(Self {
            steps: value.get("steps")?.as_array()?.clone(),
            config: value["config"].clone(),
            stage_type: text(&value["stage_type"]).parse().unwrap(),
            rules: MatchRules {
                decision: text(&rules["decision"]).parse().unwrap(),
                unit: text(&rules["result_unit"]).parse().unwrap(),
                best_of: number(&rules["best_of"]),
            },
            entries: value["entries"].as_array().unwrap().iter().map(text).collect(),
        })
    }

    pub fn seed(&self, value: &Value) -> Seed {
        Seed::from_index(self.entries.iter().position(|entry| value == entry).unwrap())
    }

    pub fn name(&self, seed: Seed) -> &str {
        &self.entries[seed.index()]
    }

    pub fn create(&self) -> Result<Stage, EngineError> {
        Stage::new(&StageConfig::parse(self.stage_type, &self.config)?, self.entries.len(), self.rules)
    }

    pub fn occupant(&self, occupant: Occupant) -> Value {
        match occupant {
            Occupant::Unknown => Value::Null,
            Occupant::Empty => json!("empty"),
            Occupant::Entry(seed) => json!(self.name(seed)),
        }
    }

    pub fn encounters(&self, encounters: &[Encounter]) -> Value {
        let source = |source: Source| match source {
            Source::Seed(seed) => json!({"type": "seed", "seed": seed}),
            Source::Winner(key) => json!({"type": "winner", "match": key.to_string()}),
            Source::Loser(key) => json!({"type": "loser", "match": key.to_string()}),
            Source::Entry(_) => json!({"type": "entry"}),
            Source::Empty => json!({"type": "empty"}),
        };
        let describe = |encounter: &Encounter| {
            let key = encounter.key;
            json!({
                "key": key.to_string(),
                "group": match key.kind {
                    GroupKind::Pool | GroupKind::Swiss => json!(key.group),
                    GroupKind::Ffa => json!(key.position),
                    kind => json!(kind),
                },
                "round": key.round,
                "position": key.position,
                "best_of": encounter.best_of,
                "state": encounter.state.as_str(),
                "outcome": encounter.state.outcome(),
                "winner": self.occupant(encounter.winner),
                "slots": encounter.slots.iter().map(|slot| json!({
                    "source": source(slot.source),
                    "entry": self.occupant(slot.occupant),
                    "score": slot.score,
                })).collect::<Vec<_>>(),
            })
        };
        json!({"matches": encounters.iter().map(describe).collect::<Vec<_>>()})
    }

    pub fn groups(&self, standings: &[GroupStanding]) -> Value {
        let row = |row: &bracket::Row| {
            let mut value = serde_json::to_value(row.stats).unwrap();
            value["rank"] = json!(row.rank);
            value["entry"] = json!(self.name(row.seed));
            if let Some((from, to)) = row.placement {
                value["placement"] = json!({"from": from, "to": to});
            }
            if let Some(status) = row.status {
                value["status"] = json!(status);
            }
            value
        };
        let group = |standing: &GroupStanding| json!({"group": standing.group, "rows": standing.rows.iter().map(row).collect::<Vec<_>>()});
        json!({"groups": standings.iter().map(group).collect::<Vec<_>>()})
    }

    pub fn stage_step(&self, stage: &mut Stage, step: &Value) -> Result<Value, EngineError> {
        Ok(match step["op"].as_str().unwrap() {
            "generate" => self.encounters(&stage.generate()?),
            "record" => self.encounters(&stage.record(key(step), result(step))?),
            "withdraw" => self.encounters(&stage.withdraw(self.seed(&step["entry"]))?),
            "standings" => self.groups(&stage.standings()),
            "is_complete" => json!({"complete": stage.is_complete()}),
            "qualifiers" => {
                let rule: Qualification = serde_json::from_value(step["rule"].clone()).unwrap();
                let entries: Vec<&str> = stage.qualifiers(&rule)?.into_iter().map(|seed| self.name(seed)).collect();
                json!({"entries": entries})
            }
            op => panic!("opération inconnue : {op}"),
        })
    }

    /// Joue les étapes d'un cas. `create` donne l'étape vide et `persist` ce qu'il en reste après chaque
    /// opération, réussie ou refusée ; `engine` y retrouve le moteur.
    pub fn play<S>(
        &self,
        mut create: impl FnMut() -> Result<S, EngineError>,
        engine: impl Fn(&mut S) -> &mut Stage,
        mut persist: impl FnMut(S, &Value) -> S,
    ) {
        let mut held: Option<S> = None;
        for (i, step) in self.steps.iter().enumerate() {
            let actual = match &mut held {
                Some(held) => self.stage_step(engine(held), step),
                None => create().and_then(|created| self.stage_step(engine(held.insert(created)), step)),
            };
            assert_eq!(step["expect"], outcome(actual), "étape {i}");
            held = held.map(|held| persist(held, step));
        }
    }

    pub fn play_ladder(&self) {
        let StageConfig::Ladder(config) = StageConfig::parse(self.stage_type, &self.config).unwrap() else { unreachable!() };
        let initial = vec![config.initial_rating; self.entries.len()];
        let mut ladder = Ladder::new(config, self.rules, initial);
        for (i, step) in self.steps.iter().enumerate() {
            assert_eq!(step["expect"], outcome(self.ladder_step(&mut ladder, step)), "étape {i}");
        }
    }

    pub fn ladder_step(&self, ladder: &mut Ladder, step: &Value) -> Result<Value, EngineError> {
        Ok(match step["op"].as_str().unwrap() {
            "generate" => json!({"matches": []}),
            "is_complete" => json!({"complete": ladder.is_complete()}),
            "record" => {
                let duel = (step["cancelled"] != true).then(|| Duel {
                    entries: [0, 1].map(|i| self.seed(&step["entries"][i])),
                    result: result(step),
                    completed_at: micros(&step["completed_at"]),
                });
                let rows = ladder.record(key(step), duel)?;
                let ratings: Map<String, Value> =
                    rows.iter().map(|row| (self.name(row.seed).to_owned(), json!(row.rating))).collect();
                json!({"ratings": ratings})
            }
            "standings" => {
                let joined = vec![micros(&step["joined_at"]); self.entries.len()];
                let standing = ladder.standings(micros(&step["as_of"]), &joined, &BTreeSet::new())?;
                let rows: Vec<Value> = (1..)
                    .zip(&standing.rows)
                    .map(|(rank, row)| {
                        json!({"rank": rank, "entry": self.name(row.seed), "rating": row.rating, "wins": row.wins, "draws": row.draws, "losses": row.losses})
                    })
                    .collect();
                let inactive: Vec<&str> = standing.inactive.iter().map(|row| self.name(row.seed)).collect();
                json!({"rows": rows, "inactive": inactive})
            }
            op => panic!("opération inconnue : {op}"),
        })
    }
}

pub fn outcome(actual: Result<Value, EngineError>) -> Value {
    actual.unwrap_or_else(|error| json!({"error": error.code()}))
}

pub fn number(value: &Value) -> u32 {
    value.as_u64().unwrap().try_into().unwrap()
}

pub fn key(step: &Value) -> Key {
    step["match"].as_str().unwrap().parse().unwrap()
}

pub fn result(step: &Value) -> MatchResult {
    let result = &step["result"];
    match result.get("games") {
        Some(games) => MatchResult::Played(serde_json::from_value(games.clone()).unwrap()),
        None => MatchResult::Forfeit(serde_json::from_value(result["forfeit"].clone()).unwrap()),
    }
}

pub fn micros(date: &Value) -> i64 {
    let format = &time::format_description::well_known::Rfc3339;
    let date = time::OffsetDateTime::parse(date.as_str().unwrap(), format).unwrap();
    (date.unix_timestamp_nanos() / 1000).try_into().unwrap()
}

/// Joue chaque cas, sur plusieurs fils, et rassemble les échecs pour les voir tous d'un coup.
pub fn play_all(play: impl Fn(&Case) + Sync + std::panic::RefUnwindSafe) {
    let failed = Mutex::new(Vec::new());
    let files = files();
    std::thread::scope(|scope| {
        for chunk in files.chunks(files.len().div_ceil(8).max(1)) {
            let (failed, play) = (&failed, &play);
            scope.spawn(move || {
                for file in chunk {
                    let Some(case) = Case::read(&load(file)) else { continue };
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| play(&case))).is_err() {
                        failed.lock().unwrap().push(file.clone());
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{} cas en échec : {failed:#?}", failed.len());
}
