//! Rejoue les vecteurs communs en enregistrant puis en relisant l'étape après chaque opération.
//!
//! Demande une base migrée dans `TEST_DATABASE_URL` ; chaque cas y est annulé à la fin.
//! Lancer avec `cargo test -p store -- --ignored`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "un test échoue en paniquant")]

#[path = "../../bracket/tests/support/mod.rs"]
mod support;

use std::collections::{BTreeMap, HashMap};

use bracket::{EngineError, StageType};
use domain::{AccountId, EntryId, Game, GlobalRole, Identity, MatchId, MatchState, Refusal, StageId, Timestamp, TournamentId};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use support::Case;
use tokio::runtime::{Builder, Runtime};

use crate::board::Board;
use crate::stages::Stage;
use crate::tournaments::Tournament;
use crate::{Error, Locked, fresh, ladder, matches, stages, tournaments};

#[test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
fn scenarios_through_postgresql() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL");
    support::play_all(|case| {
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let mut db = runtime.block_on(PgConnection::connect(&url)).unwrap();
        runtime.block_on(sqlx::query("BEGIN").execute(&mut db)).unwrap();
        // La connexion fermée sans COMMIT annule tout.
        let (tournament, stage) = runtime.block_on(prepare(&mut db, case));
        if case.stage_type == StageType::Ladder {
            runtime.block_on(play_ladder(&mut db, case, &tournament, &stage));
        } else {
            play(&runtime, &mut db, case, &tournament, &stage);
        }
    });
}

async fn run(db: &mut PgConnection, sql: String) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(db).await.unwrap();
}

async fn prepare(db: &mut PgConnection, case: &Case) -> (Locked<Tournament>, Stage) {
    let (tournament, stage, game): (TournamentId, StageId, domain::GameId) = (fresh(), fresh(), fresh());
    let ruleset = json!({
        "structure": if case.stage_type == StageType::FfaPoints { "ffa" } else { "duel" }, "roster_size": 1,
        "decision": case.rules.decision, "result_unit": case.rules.unit, "best_of": case.rules.best_of,
    });
    run(
        db,
        format!(
            "INSERT INTO games (id, name, abbreviation) VALUES ('{game}', 'Vecteur {game}', 'V');
             INSERT INTO tournaments (id, slug, name, game_id, participation, ruleset, state)
             VALUES ('{tournament}', 'vecteur-{tournament}', 'Vecteur', '{game}', 'coop', '{ruleset}', 'in_progress');
             INSERT INTO stages (id, tournament_id, position, name, type, config)
             VALUES ('{stage}', '{tournament}', 1, 'Vecteur', '{}', '{}');",
            case.stage_type, case.config
        ),
    )
    .await;
    for (seed, name) in (1..).zip(&case.entries) {
        let entry: EntryId = fresh();
        run(
            db,
            format!(
                "INSERT INTO entries (id, tournament_id, kind, display_name) VALUES ('{entry}', '{tournament}', 'coop', '{name}');
                 INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed) VALUES ('{stage}', '{entry}', '{tournament}', {seed});"
            ),
        )
        .await;
    }
    let admin = Identity { account: fresh::<AccountId>(), player: None, role: Some(GlobalRole::Admin) };
    (tournaments::lock(db, Some(&admin), tournament).await.unwrap(), stages::get(db, stage).await.unwrap())
}

fn engine_error(error: Error) -> EngineError {
    match error {
        Error::Refused(Refusal::Engine(error)) => error,
        other => panic!("{other}"),
    }
}

fn games(step: &Value) -> Option<Vec<Game>> {
    let games: Vec<Vec<Option<i64>>> = serde_json::from_value(step["result"].get("games")?.clone()).unwrap();
    Some(games.into_iter().map(|values| Game { values, map_id: None, option_ids: Vec::new() }).collect())
}

/// Version et contenu de chaque rencontre.
async fn content(db: &mut PgConnection, stage: StageId) -> BTreeMap<String, Value> {
    let known = matches::of_stage(db, stage).await.unwrap();
    known.into_iter().map(|m| (m.key.to_string(), serde_json::to_value(m).unwrap())).collect()
}

fn play(runtime: &Runtime, db: &mut PgConnection, case: &Case, tournament: &Locked<Tournament>, stage: &Stage) {
    let db = std::cell::RefCell::new(db);
    let running = tournament.running().unwrap();
    case.play(
        || runtime.block_on(Board::load(&mut db.borrow_mut(), stage, &tournament.ruleset)).map_err(engine_error),
        |board| &mut board.engine,
        |board, step| {
            let mut db = db.borrow_mut();
            runtime.block_on(async {
                let db = &mut **db;
                board.save(db, running, None).await.unwrap();
                if let Some(games) = games(step).filter(|_| step["op"] == "record" && step["expect"].get("error").is_none()) {
                    let key = step["match"].as_str().unwrap();
                    let id: MatchId = serde_json::from_value(content(db, stage.id).await[key]["id"].clone()).unwrap();
                    matches::write_games(db, id, &games).await.unwrap();
                }
                run(db, "SET CONSTRAINTS ALL IMMEDIATE; SET CONSTRAINTS ALL DEFERRED".to_owned()).await;
                // Enregistrer sans rien changer ne doit rien écrire.
                let before = content(db, stage.id).await;
                let unchanged = Board::load(db, stage, &tournament.ruleset).await.unwrap();
                unchanged.save(db, running, None).await.unwrap();
                assert_eq!(before, content(db, stage.id).await);
                Board::load(db, stage, &tournament.ruleset).await.unwrap()
            })
        },
    );
}

async fn play_ladder(db: &mut PgConnection, case: &Case, tournament: &Locked<Tournament>, stage: &Stage) {
    let running = tournament.running().unwrap();
    ladder::open(db, stage).await.unwrap();
    let entries = stages::active_entries(db, stage.id).await.unwrap();
    let mut ids: HashMap<String, MatchId> = HashMap::new();
    for (i, step) in case.steps.iter().enumerate().filter(|(_, step)| step["op"] == "record") {
        let sides = step["entries"].as_array().map(|_| [0, 1].map(|side| entries[case.seed(&step["entries"][side]).index()]));
        if sides.is_some_and(|[a, b]| a == b) {
            // La base et l'API refusent déjà de créer cette rencontre.
            continue;
        }
        let at = Timestamp::parse(step["completed_at"].as_str().unwrap_or("2026-01-01T00:00:00Z")).unwrap();
        let key = step["match"].as_str().unwrap().to_owned();
        let id = match ids.get(&key) {
            Some(id) => *id,
            None => ladder::create_match(db, running, stage, case.rules.best_of, sides.unwrap(), at).await.unwrap(),
        };
        ids.insert(key, id);
        if let Some([a, b]) = sides {
            // Un vecteur corrige aussi les participants, ce que l'API ne permet pas.
            run(
                db,
                format!(
                    "DELETE FROM match_slots WHERE match_id = '{id}';
                     INSERT INTO match_slots (match_id, stage_id, number, source_type, entry_id)
                     VALUES ('{id}', '{stage}', 1, 'entry', '{a}'), ('{id}', '{stage}', 2, 'entry', '{b}');",
                    stage = stage.id
                ),
            )
            .await;
        }
        if step["cancelled"] == true {
            ladder::reset(db, id, MatchState::Cancelled).await.unwrap();
        } else {
            let m = matches::get(db, id).await.unwrap();
            match ladder::record(db, running, &m, &support::result(step), Some(at), false).await {
                Ok(()) => {
                    if let Some(games) = games(step) {
                        matches::write_games(db, id, &games).await.unwrap();
                    }
                }
                Err(error) => {
                    assert_eq!(step["expect"], json!({"error": engine_error(error).code()}), "étape {i}");
                    continue;
                }
            }
        }
        ladder::replay(db, stage, &tournament.ruleset).await.unwrap();
        let ratings: Vec<i32> = sqlx::query_scalar(
            "SELECT rating FROM ladder_ratings JOIN stage_entries USING (stage_id, entry_id) WHERE stage_id = $1 ORDER BY seed",
        )
        .bind(stage.id.0)
        .fetch_all(&mut *db)
        .await
        .unwrap();
        let ratings: serde_json::Map<String, Value> =
            case.entries.iter().cloned().zip(ratings.into_iter().map(Value::from)).collect();
        assert_eq!(step["expect"]["ratings"], Value::Object(ratings), "étape {i}");
    }
}
