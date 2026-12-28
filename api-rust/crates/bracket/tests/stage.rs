//! Comportements que les vecteurs communs ne couvrent pas.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "un test échoue en paniquant")]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use bracket::{
    Decision, Encounter, EngineError, GroupKind, Key, MatchResult, MatchRules, ResultUnit, Seed, Snapshot, SnapshotError, Source,
    Stage, StageConfig, StageType, State,
};
use serde_json::{Value, json};

const RULES: MatchRules = MatchRules { decision: Decision::Games, unit: ResultUnit::Score, best_of: 1 };

fn stage(stage_type: StageType, entries: usize, config: &Value) -> Result<Stage, EngineError> {
    Stage::new(&StageConfig::parse(stage_type, config)?, entries, RULES)
}

fn key(text: &str) -> Key {
    text.parse().unwrap()
}

fn score(a: i64, b: i64) -> MatchResult {
    MatchResult::Played(vec![vec![Some(a), Some(b)]])
}

fn keys(encounters: &[Encounter]) -> Vec<String> {
    encounters.iter().map(|encounter| encounter.key.to_string()).collect()
}

fn seeds(numbers: &[usize]) -> Vec<Seed> {
    numbers.iter().map(|number| Seed::from_index(number - 1)).collect()
}

#[test]
fn keys_round_trip() {
    for text in ["G2-R3-M1", "W-R1-M4", "L-R2-M1", "F-R2-M1", "P-R1-M1", "S-R5-M12", "H-R1-M3", "D-M12"] {
        assert_eq!(key(text).to_string(), text);
    }
    for text in ["", "W", "W-R1", "W-R0-M1", "X-R1-M1", "G1-R1-M1-M1", "D-R1-M1", "W-R1-M-1"] {
        assert!(text.parse::<Key>().is_err(), "{text}");
    }
}

/// `domain.md`, § 5.5 : une correction est refusée dès que le tour suivant est généré.
#[test]
fn swiss_correction_stops_at_the_next_round() {
    let mut stage = stage(StageType::Swiss, 4, &json!({})).unwrap();
    for encounter in stage.generate().unwrap() {
        stage.record(encounter.key, score(1, 0)).unwrap();
    }
    stage.record(key("S-R1-M1"), score(0, 1)).unwrap();
    stage.generate().unwrap();
    let before = stage.encounters().to_vec();
    assert_eq!(stage.record(key("S-R1-M1"), score(1, 0)), Err(EngineError::DownstreamStarted));
    assert_eq!(stage.reopen(key("S-R1-M1")), Err(EngineError::DownstreamStarted));
    assert_eq!(stage.encounters(), before);
}

#[test]
fn refused_generation_leaves_nothing_behind() {
    let config = json!({"best_of_overrides": [{"bracket": "winners", "rounds_from_end": 1, "best_of": 2}]});
    let mut tree = stage(StageType::SingleElimination, 8, &config).unwrap();
    assert_eq!(tree.generate(), Err(EngineError::InvalidConfig));
    assert!(tree.encounters().is_empty() && !tree.is_complete());

    let mut pools = stage(StageType::RoundRobin, 33, &json!({})).unwrap();
    assert_eq!(pools.generate(), Err(EngineError::InvalidConfig));
    assert!(pools.snapshot().pools.is_empty() && pools.standings().is_empty());
}

/// Un arbre importé garde ses liens : ici, les demi-finales alimentent la finale en ordre inverse.
#[test]
fn restored_bracket_keeps_its_own_links() {
    let duel = |name: &str, sources| Encounter::new(key(name), 1, sources);
    let snapshot = Snapshot {
        encounters: vec![
            duel("W-R1-M1", [Source::Seed(1), Source::Seed(2)]),
            duel("W-R1-M2", [Source::Seed(3), Source::Seed(4)]),
            duel("W-R2-M1", [Source::Winner(key("W-R1-M2")), Source::Winner(key("W-R1-M1"))]),
        ],
        results: BTreeMap::from([(key("W-R1-M1"), score(1, 0))]),
        ..Snapshot::default()
    };
    let config = StageConfig::parse(StageType::SingleElimination, &json!({})).unwrap();
    let mut stage = Stage::restore(&config, 4, RULES, snapshot).unwrap();
    let changed = stage.record(key("W-R1-M2"), score(0, 1)).unwrap();
    assert_eq!(keys(&changed), ["W-R1-M2", "W-R2-M1"]);
    assert_eq!(changed[1].present().collect::<Vec<_>>(), seeds(&[4, 1]));
    stage.record(key("W-R2-M1"), score(1, 0)).unwrap();
    assert!(stage.is_complete());
    let order: Vec<Seed> = stage.standings()[0].rows.iter().map(|row| row.seed).collect();
    assert_eq!(order, seeds(&[4, 1, 2, 3]));
}

/// L'ordre de lecture en base n'est pas forcément celui des dépendances.
#[test]
fn restore_accepts_any_order() {
    let config = StageConfig::parse(StageType::DoubleElimination, &json!({"grand_final": "reset"})).unwrap();
    let mut stage = Stage::new(&config, 8, RULES).unwrap();
    stage.generate().unwrap();
    stage.record(key("W-R1-M1"), score(1, 0)).unwrap();
    let mut snapshot = stage.snapshot();
    snapshot.encounters.reverse();
    let mut other = Stage::restore(&config, 8, RULES, snapshot).unwrap();
    stage.record(key("W-R1-M2"), score(1, 0)).unwrap();
    other.record(key("W-R1-M2"), score(1, 0)).unwrap();
    for encounter in stage.encounters() {
        assert_eq!(Some(encounter), other.encounter(encounter.key));
    }
}

#[test]
fn incoherent_snapshot_is_refused() {
    let config = StageConfig::parse(StageType::SingleElimination, &json!({})).unwrap();
    let restore = |sources| {
        let encounters = vec![Encounter::new(key("W-R1-M1"), 1, sources)];
        Stage::restore(&config, 2, RULES, Snapshot { encounters, ..Snapshot::default() }).map(|_| ()).unwrap_err()
    };
    assert_eq!(restore([Source::Seed(1), Source::Winner(key("W-R9-M1"))]), SnapshotError::Source(key("W-R1-M1")));
    assert_eq!(restore([Source::Seed(1), Source::Winner(key("W-R1-M1"))]), SnapshotError::Source(key("W-R1-M1")));
    assert_eq!(restore([Source::Seed(1), Source::Entry(Seed::from_index(2))]), SnapshotError::Entry(key("W-R1-M1")));
}

#[test]
fn reopening_and_reinstating_undo_their_effects() {
    let mut stage = stage(StageType::SingleElimination, 4, &json!({})).unwrap();
    stage.generate().unwrap();
    let start = stage.snapshot();
    let blank = stage.encounters().to_vec();
    assert_eq!(stage.reopen(key("W-R1-M1")), Err(EngineError::MatchNotReady));
    stage.record(key("W-R1-M1"), score(1, 0)).unwrap();
    assert_eq!(stage.dependents(key("W-R1-M1")), [key("W-R2-M1")]);
    stage.reopen(key("W-R1-M1")).unwrap();
    assert_eq!(stage.encounters(), blank);

    let first = Seed::from_index(0);
    assert_eq!(stage.reinstate(first), Err(EngineError::InvalidResult));
    stage.withdraw(first).unwrap();
    assert!(stage.encounters()[0].state.is_completed() && stage.is_withdrawn(first));
    stage.reinstate(first).unwrap();
    assert_eq!(stage.snapshot(), start);

    // Une rencontre rouverte n'est plus acquise pour qui s'est retiré depuis.
    stage.record(key("W-R1-M1"), score(1, 0)).unwrap();
    stage.withdraw(first).unwrap();
    stage.reopen(key("W-R1-M1")).unwrap();
    let reopened = stage.encounter(key("W-R1-M1")).unwrap();
    assert_eq!(reopened.state, State::Completed(bracket::Outcome::Forfeit));
    assert!(reopened.loser.is(first));
}

#[test]
fn invalid_configurations() {
    let ffa = |table: Value, rounds: Value| json!({"heat_size": 4, "points_table": table, "rounds": rounds});
    let cases = [
        ("critère sans objet en poules", StageType::RoundRobin, 4, json!({"tie_breakers": ["buchholz"]})),
        ("type de valeur", StageType::RoundRobin, 4, json!({"groups": "deux"})),
        ("aucune poule", StageType::RoundRobin, 4, json!({"groups": 0})),
        ("seuil isolé", StageType::Swiss, 8, json!({"wins_to_advance": 3})),
        ("suisse trop grand", StageType::Swiss, 257, json!({})),
        ("arrêt hors puissance de 2", StageType::SingleElimination, 8, json!({"stop_at": 3})),
        ("barème croissant", StageType::FfaPoints, 4, ffa(json!([1, 2]), json!([{}]))),
        ("série vide en poules", StageType::RoundRobin, 4, json!({"best_of": 0})),
        ("poule trop grande", StageType::RoundRobin, 33, json!({})),
        ("seuil nul", StageType::Swiss, 8, json!({"wins_to_advance": 0, "losses_to_eliminate": 3})),
        ("aucun tour suisse", StageType::Swiss, 8, json!({"rounds": 0})),
        ("heat sans course", StageType::FfaPoints, 4, ffa(json!([1]), json!([{"games": 0}]))),
        ("FFA sans tour", StageType::FfaPoints, 4, ffa(json!([1]), json!([]))),
    ];
    for (label, stage_type, entries, config) in cases {
        let refused = stage(stage_type, entries, &config).and_then(|mut stage| stage.generate());
        assert_eq!(refused, Err(EngineError::InvalidConfig), "{label}");
    }
}

#[test]
fn completed_configuration_shows_defaults() {
    let completed = |stage_type, config: Value| StageConfig::parse(stage_type, &config).unwrap().completed(RULES);
    let ladder = completed(StageType::Ladder, json!({"inactivity_days": null}));
    assert_eq!(ladder["inactivity_days"], Value::Null);
    assert_eq!(ladder["max_open_challenges"], json!(3));
    let swiss = completed(StageType::Swiss, json!({}));
    assert_eq!(swiss["best_of"], json!(1));
    assert!(swiss.get("best_of_decisive").is_none() && swiss.get("rounds").is_none());
    let thresholds = completed(StageType::Swiss, json!({"wins_to_advance": 3, "losses_to_eliminate": 3, "best_of": 3}));
    assert_eq!(thresholds["best_of_decisive"], json!(3));
}

/// Aucune configuration ne contrôle l'effectif : une série paire sans nul possible est refusée d'avance.
#[test]
fn even_series_need_a_way_to_draw() {
    let check = |stage_type, config: Value| StageConfig::parse(stage_type, &config).unwrap().check(RULES);
    assert_eq!(check(StageType::RoundRobin, json!({"best_of": 2})), Ok(()));
    assert_eq!(check(StageType::Swiss, json!({"best_of": 2})), Ok(()));
    assert_eq!(check(StageType::SingleElimination, json!({"best_of": 2})), Err(EngineError::InvalidConfig));
    let thresholds = json!({"wins_to_advance": 3, "losses_to_eliminate": 3, "best_of_decisive": 2});
    assert_eq!(check(StageType::Swiss, thresholds), Err(EngineError::InvalidConfig));
}

/// Le plus grand suisse accepté va jusqu'au bout, sans revanche tant qu'il en existe une solution.
#[test]
fn largest_swiss_stays_quick() {
    let mut stage = stage(StageType::Swiss, 256, &json!({"rounds": 12})).unwrap();
    let mut met = std::collections::BTreeSet::new();
    let mut slowest = Duration::ZERO;
    while !stage.is_complete() {
        let start = Instant::now();
        let round = stage.generate().unwrap();
        slowest = slowest.max(start.elapsed());
        assert_eq!(round.len(), 128);
        for encounter in round {
            assert_eq!(encounter.key.kind, GroupKind::Swiss);
            let pair: Vec<Seed> = encounter.present().collect();
            assert!(met.insert((pair[0].min(pair[1]), pair[0].max(pair[1]))), "revanche : {pair:?}");
        }
        // Résultats d'un bloc, comme une relecture depuis la base.
        let mut snapshot = stage.snapshot();
        for encounter in &snapshot.encounters {
            let upset = (encounter.key.position * 7 + encounter.key.round * 3).is_multiple_of(5);
            snapshot.results.entry(encounter.key).or_insert_with(|| if upset { score(0, 1) } else { score(1, 0) });
        }
        let config = StageConfig::parse(StageType::Swiss, &json!({"rounds": 12})).unwrap();
        stage = Stage::restore(&config, 256, RULES, snapshot).unwrap();
    }
    println!("tour le plus lent : {slowest:?}");
    assert!(slowest < Duration::from_secs(5), "{slowest:?}");
}
