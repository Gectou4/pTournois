//! Joue tous les cas de `contract/vectors`, à l'identique et dans l'ordre.
//!
//! `VECTORS_DIR` désigne un autre dossier de cas, par exemple ceux du générateur aléatoire.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "un test échoue en paniquant")]

mod support;

use std::path::Path;

use bracket::seeding::{Qualified, bracket_order, separate_groups, serpentine};
use bracket::{Seed, Stage, StageConfig, StageType, elo_delta};
use serde_json::{Value, json};
use support::{Case, files, load, number, play_all};

const EXPECTED_FILES: usize = 123;

#[test]
fn every_vector_is_read() {
    if std::env::var_os("VECTORS_DIR").is_none() {
        let files = files();
        assert_eq!(files.len(), EXPECTED_FILES);
        assert_eq!(files.iter().filter(|file| load(file).get("steps").is_some()).count(), EXPECTED_FILES - 4);
    }
}

#[test]
fn scenarios() {
    play_all(|case| play(case, false));
}

/// Une étape relue depuis son instantané se comporte comme celle restée en mémoire.
#[test]
fn scenarios_restored_after_each_step() {
    play_all(|case| play(case, true));
}

fn play(case: &Case, restored: bool) {
    if case.stage_type == StageType::Ladder {
        return case.play_ladder();
    }
    let restore = |stage: Stage| {
        let config = StageConfig::parse(case.stage_type, &case.config).unwrap();
        let copy = Stage::restore(&config, case.entries.len(), case.rules, stage.snapshot()).unwrap();
        assert_eq!(stage.encounters(), copy.encounters());
        copy
    };
    case.play(|| case.create(), |stage| stage, |stage, _| if restored { restore(stage) } else { stage });
}

fn table(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contract/vectors").join(name);
    load(&path)["cases"].as_array().unwrap().clone()
}

#[test]
fn bracket_orders() {
    for case in table("seeding/bracket-order.json") {
        assert_eq!(case["expect"], json!(bracket_order(number(&case["size"]) as usize)));
    }
}

#[test]
fn serpentines() {
    for case in table("seeding/serpentine.json") {
        assert_eq!(case["expect"], json!(serpentine(1..=number(&case["entries"]), number(&case["groups"]) as usize)));
    }
}

#[test]
fn groups_are_separated() {
    for case in table("seeding/avoid-same-group.json") {
        let seeds = case["seeds"].as_array().unwrap();
        let qualified = seeds
            .iter()
            .enumerate()
            .map(|(i, seed)| Qualified { group: number(&seed["group"]), rank: number(&seed["rank"]), seed: Seed::from_index(i) })
            .collect();
        let actual: Vec<&Value> = separate_groups(qualified).into_iter().map(|seed| &seeds[seed.seed.index()]["entry"]).collect();
        assert_eq!(case["expect"], json!(actual), "{}", case["label"]);
    }
}

#[test]
fn elo_deltas() {
    for case in table("ladder/elo.json") {
        let half_points = match case["result"].as_str().unwrap() {
            "win" => 2,
            "draw" => 1,
            _ => 0,
        };
        let value = |name: &str| case[name].as_i64().unwrap();
        let delta = elo_delta(value("rating_a"), value("rating_b"), half_points, value("k_factor"), value("max_diff"));
        assert_eq!(case["expect"], json!(delta), "{case}");
    }
}
