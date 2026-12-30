//! Règles que seule la base peut montrer : attentes de verrou, requêtes simultanées, états rares.
//!
//! Demande une base migrée dans `TEST_DATABASE_URL`. Lancer avec `cargo test -p store -- --ignored`.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "un test échoue en paniquant")]

use std::net::{IpAddr, Ipv6Addr};
use std::time::Duration;

use domain::{AccountId, ConflictCode, EntryId, EntryState, GameId, GlobalRole, Identity, StaffRole, StageId, TournamentId};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use tokio::task::JoinSet;

use crate::passwords::{self, Limits};
use crate::{Error, connect, entries, fresh, stages, tournaments};

fn pool() -> PgPool {
    connect(&std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL")).unwrap()
}

async fn run(db: &mut PgConnection, sql: String) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(db).await.unwrap();
}

async fn tournament(db: &mut PgConnection, state: &str, capacity: u32) -> TournamentId {
    let (id, game): (TournamentId, GameId) = (fresh(), fresh());
    let reason = if state == "cancelled" { "'Essai'" } else { "NULL" };
    let ruleset = r#"{"structure": "duel", "roster_size": 1, "best_of": 1, "decision": "games", "result_unit": "score"}"#;
    run(
        db,
        format!(
            "INSERT INTO games (id, name, abbreviation) VALUES ('{game}', 'Règles {game}', 'R');
             INSERT INTO tournaments (id, slug, name, game_id, participation, ruleset, state, cancel_reason, capacity)
             VALUES ('{id}', 'regles-{id}', 'Règles', '{game}', 'coop', '{ruleset}', '{state}', {reason}, {capacity});"
        ),
    )
    .await;
    id
}

async fn entry(db: &mut PgConnection, tournament: TournamentId, state: &str) -> EntryId {
    let id: EntryId = fresh();
    run(
        db,
        format!(
            "INSERT INTO entries (id, tournament_id, kind, display_name, state) VALUES ('{id}', '{tournament}', 'coop', 'X', '{state}')"
        ),
    )
    .await;
    id
}

/// Étape à venir où ce participant est attendu.
async fn stage(db: &mut PgConnection, tournament: TournamentId, entry: EntryId) -> StageId {
    let id: StageId = fresh();
    run(
        db,
        format!(
            "INSERT INTO stages (id, tournament_id, position, name, type) VALUES ('{id}', '{tournament}', 1, 'Arbre', 'single_elimination');
             INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed) VALUES ('{id}', '{entry}', '{tournament}', 1);"
        ),
    )
    .await;
    id
}

fn admin() -> Identity {
    Identity { account: fresh(), player: None, role: Some(GlobalRole::Admin) }
}

fn code<T>(result: Result<T, Error>) -> Option<ConflictCode> {
    match result {
        Err(Error::Refused(domain::Refusal::Conflict { code, .. })) => Some(code),
        _ => None,
    }
}

#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn a_disqualified_entry_does_not_exceed_the_capacity() {
    let mut tx = pool().begin().await.unwrap();
    let id = tournament(&mut tx, "in_progress", 2).await;
    entry(&mut tx, id, "active").await;
    let out = entry(&mut tx, id, "disqualified").await;
    stage(&mut tx, id, out).await;
    let locked = tournaments::lock(&mut tx, Some(&admin()), id).await.unwrap();
    let out = entries::get(&mut tx, out).await.unwrap();
    let late = entry(&mut tx, id, "active").await;
    let refused = entries::transition(&mut tx, &locked, &out, EntryState::Active, None).await;
    assert_eq!(code(refused), Some(ConflictCode::InvalidTransition));
    run(&mut tx, format!("UPDATE entries SET state = 'withdrawn' WHERE id = '{late}'")).await;
    entries::transition(&mut tx, &locked, &out, EntryState::Active, None).await.unwrap();
}

#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn a_finished_tournament_keeps_its_stage_order() {
    let mut tx = pool().begin().await.unwrap();
    for (state, expected) in
        [("completed", Some(ConflictCode::StageLocked)), ("cancelled", Some(ConflictCode::StageLocked)), ("in_progress", None)]
    {
        let id = tournament(&mut tx, state, 2).await;
        let first = entry(&mut tx, id, "active").await;
        let stage = stage(&mut tx, id, first).await;
        let locked = tournaments::lock(&mut tx, Some(&admin()), id).await.unwrap();
        let stage = stages::get(&mut tx, stage).await.unwrap();
        let order = serde_json::from_value(serde_json::json!({"method": "random"})).unwrap();
        let result = stages::reorder(&mut tx, &locked, &stage, order).await;
        assert_eq!(result.is_ok(), expected.is_none(), "{state}");
        assert_eq!(code(result), expected, "{state}");
    }
}

#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn a_suspended_account_cannot_use_a_reset_code() {
    let mut tx = pool().begin().await.unwrap();
    let account: AccountId = fresh();
    run(
        &mut tx,
        format!("INSERT INTO accounts (id, email, status) VALUES ('{account}', '{account}@conformite.test', 'suspended')"),
    )
    .await;
    passwords::create_reset(&mut tx, account, b"code", 1).await.unwrap();
    assert_eq!(passwords::use_reset(&mut tx, b"code").await.unwrap(), None);
    run(&mut tx, format!("UPDATE accounts SET status = 'active' WHERE id = '{account}'")).await;
    assert_eq!(passwords::use_reset(&mut tx, b"code").await.unwrap(), Some(account));
}

#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn a_role_removed_while_waiting_for_the_lock_is_lost() {
    let pool = pool();
    let mut db = pool.acquire().await.unwrap();
    let account: AccountId = fresh();
    let id = tournament(&mut db, "in_progress", 2).await;
    run(
        &mut db,
        format!(
            "INSERT INTO accounts (id, email) VALUES ('{account}', '{account}@conformite.test');
             INSERT INTO tournament_staff (tournament_id, account_id, role) VALUES ('{id}', '{account}', 'organizer');"
        ),
    )
    .await;
    let me = Identity { account, player: None, role: None };

    let mut first = pool.begin().await.unwrap();
    tournaments::lock(&mut first, Some(&me), id).await.unwrap().require(StaffRole::Organizer).unwrap();
    let mut second = pool.begin().await.unwrap();
    let waiting =
        tokio::spawn(async move { tournaments::lock(&mut second, Some(&me), id).await.unwrap().grants(StaffRole::Referee) });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!waiting.is_finished(), "la seconde transaction doit attendre");
    run(&mut first, format!("DELETE FROM tournament_staff WHERE account_id = '{account}'")).await;
    first.commit().await.unwrap();
    assert!(!waiting.await.unwrap(), "le rôle retiré ne vaut plus");

    run(&mut db, format!("DELETE FROM tournaments WHERE id = '{id}'; DELETE FROM accounts WHERE id = '{account}'")).await;
}

#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn simultaneous_attempts_stay_within_the_limits() {
    let pool = pool();
    // Une adresse neuve à chaque passage.
    let ip = IpAddr::V6(Ipv6Addr::from(fresh::<uuid::Uuid>().as_u128()));
    let limits = Limits { minutes: 15, per_identifier: 3, per_ip: 5 };
    let mut tasks = JoinSet::new();
    for i in 0..24 {
        let pool = pool.clone();
        // La moitié vise le même compte, l'autre un compte à chaque fois.
        let identifier = if i % 2 == 0 { "Cible".to_owned() } else { format!("compte-{i}") };
        tasks.spawn(async move {
            let mut tx = pool.begin().await.unwrap();
            let wait = passwords::reserve(&mut tx, ip, &identifier, limits).await.unwrap();
            tx.commit().await.unwrap();
            (i % 2 == 0, wait.is_none())
        });
    }
    let accepted: Vec<bool> =
        tasks.join_all().await.into_iter().filter(|(_, accepted)| *accepted).map(|(same, _)| same).collect();
    assert_eq!(accepted.len(), 5);
    assert!(accepted.iter().filter(|same| **same).count() <= 3);

    let mut db = pool.acquire().await.unwrap();
    passwords::forget(&mut db, ip, "CIBLE").await.unwrap();
    run(&mut db, format!("DELETE FROM login_failures WHERE ip = '{ip}'")).await;
}

/// Le compteur ne dépend d'aucune session, et ne garde pas les adresses plus longtemps que nécessaire.
#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn registrations_count_for_a_limited_time() {
    let mut tx = pool().begin().await.unwrap();
    let ip = IpAddr::V6(Ipv6Addr::from(fresh::<uuid::Uuid>().as_u128()));
    for expected in 1..=2 {
        passwords::count_registration(&mut tx, ip, 15).await.unwrap();
        assert_eq!(passwords::registrations(&mut tx, ip, 15).await.unwrap(), expected);
    }
    run(&mut tx, format!("UPDATE registrations SET created_at = created_at - interval '15 minutes' WHERE ip = '{ip}'")).await;
    assert_eq!(passwords::registrations(&mut tx, ip, 15).await.unwrap(), 0);
    passwords::count_registration(&mut tx, ip, 15).await.unwrap();
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM registrations WHERE ip = $1::inet")
        .bind(ip.to_string())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}

#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn a_checked_password_is_worthless_once_replaced() {
    let mut tx = pool().begin().await.unwrap();
    let account: AccountId = fresh();
    run(
        &mut tx,
        format!("INSERT INTO accounts (id, email, password_hash, password_algo) VALUES ('{account}', '{account}@conformite.test', 'ancien', 'argon2id')"),
    )
    .await;
    assert!(passwords::hold(&mut tx, account, Some("ancien")).await.unwrap());
    passwords::replace(&mut tx, account, "nouveau", None).await.unwrap();
    assert!(!passwords::hold(&mut tx, account, Some("ancien")).await.unwrap());
    assert!(!passwords::hold(&mut tx, account, None).await.unwrap());
}

/// L'ordre physique des lignes ne doit pas compter quand les positions se décalent.
#[tokio::test]
#[ignore = "demande une base dans TEST_DATABASE_URL"]
async fn deleting_a_stage_closes_the_gap() {
    let mut tx = pool().begin().await.unwrap();
    let id = tournament(&mut tx, "draft", 2).await;
    let stages: [StageId; 3] = std::array::from_fn(|_| fresh());
    for (position, stage) in (1..).zip(stages) {
        run(
            &mut tx,
            format!("INSERT INTO stages (id, tournament_id, position, name, type) VALUES ('{stage}', '{id}', {position}, 'E', 'swiss')"),
        )
        .await;
    }
    // La deuxième ligne passe après la troisième.
    run(&mut tx, format!("UPDATE stages SET name = 'F' WHERE id = '{}'", stages[1])).await;
    let locked = tournaments::lock(&mut tx, Some(&admin()), id).await.unwrap();
    let first = stages::get(&mut tx, stages[0]).await.unwrap();
    stages::delete(&mut tx, locked.not_started().unwrap(), &first).await.unwrap();
    let left = stages::of_tournament(&mut tx, id).await.unwrap();
    assert_eq!(left.iter().map(|stage| (stage.id, stage.position)).collect::<Vec<_>>(), [(stages[1], 1), (stages[2], 2)]);
}
