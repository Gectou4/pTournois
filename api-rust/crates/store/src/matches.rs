//! Lecture des rencontres, avec leurs places, leurs manches et leur veto.

use std::collections::HashMap;

use bracket::{GroupKind, Key, MatchResult, Outcome};
use domain::{
    ConflictCode, EntryId, Game, MapId, MatchId, MatchState, OptionId, SlotResult, SourceType, StageId, StageState, Timestamp,
    TournamentId, VetoAction,
};
use serde::{Serialize, Serializer};
use sqlx::types::Json;
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::Result;
use crate::error::{Error, found};
use crate::page::{Page, Paging};
use crate::stages::EntryRef;

#[derive(Clone, Debug, Serialize)]
pub struct Match {
    pub id: MatchId,
    pub stage_id: StageId,
    #[serde(serialize_with = "as_text")]
    pub key: Key,
    pub group: Group,
    pub round: i32,
    pub position: i32,
    pub best_of: i32,
    pub state: MatchState,
    pub outcome: Option<Outcome>,
    pub slots: Vec<Slot>,
    pub games: Vec<PlayedGame>,
    pub vetoes: Vec<Veto>,
    pub scheduled_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    pub version: i32,
    #[serde(skip)]
    pub(crate) stage_state: StageState,
    #[serde(skip)]
    pub(crate) rated: bool,
    #[serde(skip)]
    pub(crate) validation_no: Option<i64>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Group {
    pub kind: GroupKind,
    pub number: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Slot {
    pub number: i32,
    pub source: SlotSource,
    pub entry: Option<EntryRef>,
    pub score: Option<i32>,
    pub result: Option<SlotResult>,
    pub rank: Option<i32>,
    pub forfeited: bool,
    /// Forfait dû à un retrait, et non saisi.
    #[serde(skip)]
    pub(crate) auto_forfeit: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SlotSource {
    #[serde(rename = "type")]
    pub kind: SourceType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_id: Option<MatchId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_key: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlayedGame {
    pub number: i32,
    pub values: Vec<Option<i64>>,
    pub map_id: Option<MapId>,
    /// Absent si aucune place n'a choisi.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option_ids: Option<Vec<Option<OptionId>>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Veto {
    pub step: i32,
    pub slot: Option<i32>,
    pub action: VetoAction,
    pub map_id: MapId,
}

fn as_text<S: Serializer>(key: &Key, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_str(key)
}

struct Row {
    id: MatchId,
    stage_id: StageId,
    group_kind: GroupKind,
    group_number: i32,
    key: String,
    round: i32,
    position: i32,
    best_of: i32,
    state: MatchState,
    outcome: Option<Outcome>,
    rated: bool,
    validation_no: Option<i64>,
    scheduled_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
    version: i32,
    stage_state: StageState,
}

/// Rang d'une sorte de groupe dans les listes : l'ordre de [`GroupKind`].
macro_rules! select {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            Row,
            r#"SELECT m.id AS "id: _", m.stage_id AS "stage_id: _", g.kind AS "group_kind: _",
                      g.number AS group_number, m.key, m.round, m.position, m.best_of, m.state AS "state: _", m.outcome AS "outcome: _",
                      m.rated, m.validation_no, m.scheduled_at AS "scheduled_at: _", m.completed_at AS "completed_at: _", m.version,
                      s.state AS "stage_state: _"
               FROM matches m JOIN stages s ON s.id = m.stage_id
               JOIN (SELECT id, kind, number, array_position(ARRAY['pool', 'winners', 'losers', 'final', 'third_place', 'swiss', 'ffa', 'ladder'], kind) AS rank
                     FROM stage_groups) g ON g.id = m.group_id "# + $tail,
            $($arg),*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: MatchId) -> Result<Match> {
    let row = found(select!("WHERE m.id = $1", id.0).fetch_optional(&mut *db).await?)?;
    found(assemble(db, vec![row]).await?.pop())
}

pub async fn tournament_of(db: &mut PgConnection, id: MatchId) -> Result<TournamentId> {
    let row = query_scalar!("SELECT s.tournament_id FROM matches m JOIN stages s ON s.id = m.stage_id WHERE m.id = $1", id.0);
    found(row.fetch_optional(db).await?).map(TournamentId)
}

/// Toutes les rencontres d'une étape, dans l'ordre du contrat : groupe, tour, position.
pub(crate) async fn of_stage(db: &mut PgConnection, stage: StageId) -> Result<Vec<Match>> {
    let rows =
        select!("WHERE m.stage_id = $1 ORDER BY g.rank, g.number, m.round, m.position", stage.0).fetch_all(&mut *db).await?;
    assemble(db, rows).await
}

pub async fn of_round(db: &mut PgConnection, stage: StageId, round: i32) -> Result<Vec<Match>> {
    let rows = select!("WHERE m.stage_id = $1 AND m.round = $2 ORDER BY g.rank, g.number, m.round, m.position", stage.0, round);
    let rows = rows.fetch_all(&mut *db).await?;
    assemble(db, rows).await
}

#[derive(Debug, Default)]
pub struct Filter {
    pub state: Option<MatchState>,
    pub round: Option<i32>,
    pub entry: Option<EntryId>,
}

pub async fn list(db: &mut PgConnection, stage: StageId, filter: &Filter, paging: &Paging) -> Result<Page<Match>> {
    let after = paging.after::<(i32, i32, i32, i32)>()?;
    let (kind, number, round, position) = after.unwrap_or_default();
    let rows = select!(
        "WHERE m.stage_id = $1 AND ($2::text IS NULL OR m.state = $2) AND ($3::int IS NULL OR m.round = $3)
           AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM match_slots x WHERE x.match_id = m.id AND x.entry_id = $4))
           AND (g.rank, g.number, m.round, m.position) > ($5::int, $6::int, $7::int, $8::int)
         ORDER BY g.rank, g.number, m.round, m.position LIMIT $9",
        stage.0,
        filter.state.map(MatchState::as_str),
        filter.round,
        filter.entry.map(|id| id.0),
        kind,
        number,
        round,
        position,
        paging.rows()
    );
    let rows = rows.fetch_all(&mut *db).await?;
    paging.page(assemble(db, rows).await?, |m| (m.group.kind as i32 + 1, m.group.number, m.round, m.position))
}

async fn assemble(db: &mut PgConnection, rows: Vec<Row>) -> Result<Vec<Match>> {
    let ids: Vec<MatchId> = rows.iter().map(|row| row.id).collect();
    let mut slots: HashMap<MatchId, Vec<Slot>> = HashMap::new();
    for row in query!(
        r#"SELECT p.match_id AS "match_id!: MatchId", p.number AS "number!", p.source_type AS "source_type!: SourceType", p.source_seed,
                  p.source_match_id AS "source_match_id: MatchId", f.key AS "source_match_key?", p.entry_id AS "entry_id: EntryId",
                  e.display_name AS "display_name?", p.score, p.result AS "result: SlotResult", p.rank, p.forfeited AS "forfeited!", p.auto_forfeit AS "auto_forfeit!"
           FROM match_slots p LEFT JOIN matches f ON f.id = p.source_match_id LEFT JOIN entries e ON e.id = p.entry_id
           WHERE p.match_id = ANY ($1) ORDER BY p.match_id, p.number"#,
        &ids as _
    )
    .fetch_all(&mut *db)
    .await?
    {
        slots.entry(row.match_id).or_default().push(Slot {
            number: row.number,
            source: SlotSource {
                kind: row.source_type,
                seed: row.source_seed,
                match_id: row.source_match_id,
                match_key: row.source_match_key,
            },
            entry: row.entry_id.zip(row.display_name).map(|(id, display_name)| EntryRef { id, display_name }),
            score: row.score,
            result: row.result,
            rank: row.rank,
            forfeited: row.forfeited,
            auto_forfeit: row.auto_forfeit,
        });
    }
    let mut games: HashMap<MatchId, Vec<PlayedGame>> = HashMap::new();
    for row in query!(
        r#"SELECT n.match_id AS "match_id: MatchId", n.number, n.map_id AS "map_id: MapId",
                  array_agg(r.value ORDER BY r.slot) AS "values!: Vec<Option<i64>>",
                  array_agg(r.option_id ORDER BY r.slot) AS "option_ids!: Vec<Option<OptionId>>"
           FROM match_games n JOIN game_results r ON r.match_id = n.match_id AND r.game_number = n.number
           WHERE n.match_id = ANY ($1) GROUP BY n.match_id, n.number ORDER BY n.match_id, n.number"#,
        &ids as _
    )
    .fetch_all(&mut *db)
    .await?
    {
        let option_ids = Some(row.option_ids).filter(|options| options.iter().any(Option::is_some));
        let game = PlayedGame { number: row.number, values: row.values, map_id: row.map_id, option_ids };
        games.entry(row.match_id).or_default().push(game);
    }
    let mut vetoes: HashMap<MatchId, Vec<Veto>> = HashMap::new();
    for row in query!(
        r#"SELECT match_id AS "match_id: MatchId", step, slot, action AS "action: VetoAction", map_id AS "map_id: MapId"
           FROM match_vetoes WHERE match_id = ANY ($1) ORDER BY match_id, step"#,
        &ids as _
    )
    .fetch_all(db)
    .await?
    {
        let veto = Veto { step: row.step, slot: row.slot, action: row.action, map_id: row.map_id };
        vetoes.entry(row.match_id).or_default().push(veto);
    }
    let one = |row: Row| {
        Ok(Match {
            slots: slots.remove(&row.id).unwrap_or_default(),
            games: games.remove(&row.id).unwrap_or_default(),
            vetoes: vetoes.remove(&row.id).unwrap_or_default(),
            id: row.id,
            stage_id: row.stage_id,
            key: row.key.parse().map_err(Error::corrupt)?,
            group: Group { kind: row.group_kind, number: row.group_number },
            round: row.round,
            position: row.position,
            best_of: row.best_of,
            state: row.state,
            outcome: row.outcome,
            scheduled_at: row.scheduled_at,
            completed_at: row.completed_at,
            version: row.version,
            stage_state: row.stage_state,
            rated: row.rated,
            validation_no: row.validation_no,
        })
    };
    rows.into_iter().map(one).collect()
}

impl Match {
    #[must_use]
    pub fn is_ladder(&self) -> bool {
        self.group.kind == GroupKind::Ladder
    }

    /// Résultat saisi par un joueur ou un arbitre ; ni un bye, ni un forfait dû à un retrait.
    pub(crate) fn result(&self) -> Option<MatchResult> {
        if self.outcome == Some(Outcome::Played) {
            return Some(MatchResult::Played(self.games.iter().map(|game| game.values.clone()).collect()));
        }
        let entered = |slot: &&Slot| slot.forfeited && !slot.auto_forfeit;
        let forfeits: Vec<u32> = self.slots.iter().filter(entered).map(|slot| slot.number.unsigned_abs()).collect();
        (self.state == MatchState::Completed && !forfeits.is_empty()).then_some(MatchResult::Forfeit(forfeits))
    }

    /// Un bye ou un forfait dû à un retrait ne compte pas comme un début.
    pub(crate) fn has_started(&self) -> bool {
        self.state.is_underway() || self.result().is_some()
    }

    /// Une rencontre de ladder non jouée survit à la clôture, pour une éventuelle réouverture.
    pub(crate) fn require_open_stage(&self) -> Result<()> {
        if self.stage_state == StageState::Completed { Err(ConflictCode::StageComplete.into()) } else { Ok(()) }
    }

    pub(crate) fn has_auto_forfeit(&self, entry: EntryId) -> bool {
        self.slots.iter().any(|slot| slot.auto_forfeit && slot.entry.as_ref().is_some_and(|known| known.id == entry))
    }
}

/// Parmi ces rencontres, une au moins a commencé ou garde la trace d'une correction : elle ne s'efface plus.
pub(crate) async fn any_started(db: &mut PgConnection, matches: &[Match]) -> Result<bool> {
    if matches.iter().any(Match::has_started) {
        return Ok(true);
    }
    let ids: Vec<MatchId> = matches.iter().map(|m| m.id).collect();
    let corrected =
        query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM match_corrections WHERE match_id = ANY ($1)) AS "corrected!""#, &ids as _);
    Ok(corrected.fetch_one(db).await?)
}

pub(crate) async fn touch(db: &mut PgConnection, id: MatchId) -> Result<()> {
    query!("UPDATE matches SET version = version + 1, updated_at = now() WHERE id = $1", id.0).execute(db).await?;
    Ok(())
}

pub(crate) async fn set_state(db: &mut PgConnection, id: MatchId, state: MatchState) -> Result<()> {
    query!("UPDATE matches SET state = $2, version = version + 1, updated_at = now() WHERE id = $1", id.0, state.as_str())
        .execute(db)
        .await?;
    Ok(())
}

pub async fn schedule(db: &mut PgConnection, m: &Match, at: Option<Timestamp>) -> Result<()> {
    if matches!(m.state, MatchState::Completed | MatchState::Cancelled) {
        return Err(ConflictCode::InvalidTransition.into());
    }
    query!(
        "UPDATE matches SET scheduled_at = $2, version = version + 1, updated_at = now() WHERE id = $1",
        m.id.0,
        at.map(|at| at.0)
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Remplace les manches d'une rencontre.
pub(crate) async fn write_games(db: &mut PgConnection, id: MatchId, games: &[Game]) -> Result<()> {
    #[derive(Serialize)]
    struct Value {
        game: usize,
        slot: usize,
        value: Option<i64>,
        option: Option<OptionId>,
    }
    let maps: Vec<Option<uuid::Uuid>> = games.iter().map(|game| game.map_id.map(|map| map.0)).collect();
    let values: Vec<Value> = games
        .iter()
        .enumerate()
        .flat_map(|(i, game)| {
            let option = |slot: usize| game.option_ids.get(slot).copied().flatten();
            game.values.iter().enumerate().map(move |(slot, value)| Value {
                game: i + 1,
                slot: slot + 1,
                value: *value,
                option: option(slot),
            })
        })
        .collect();
    query!("DELETE FROM match_games WHERE match_id = $1", id.0).execute(&mut *db).await?;
    query!(
        "INSERT INTO match_games (match_id, number, map_id) SELECT $1, n.number, n.map FROM unnest($2::uuid[]) WITH ORDINALITY AS n (map, number)",
        id.0,
        &maps as _
    )
    .execute(&mut *db)
    .await?;
    query!(
        r#"INSERT INTO game_results (match_id, game_number, slot, value, option_id)
           SELECT $1, n.game, n.slot, n.value, n.option FROM jsonb_to_recordset($2) AS n (game int, slot int, value bigint, option uuid)"#,
        id.0,
        Json(values) as _
    )
    .execute(db)
    .await?;
    Ok(())
}
