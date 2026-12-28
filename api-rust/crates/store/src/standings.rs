//! Classement d'une étape : calculé tant qu'elle est ouverte, figé dans `stage_standings` à sa clôture.

use std::collections::HashMap;

use bracket::{EntryStatus, GroupKind, StageType};
use domain::{EntryId, Ruleset, StageId, StageState};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sqlx::types::Json;
use sqlx::{PgConnection, query};

use crate::board::Board;
use crate::error::{Error, Result};
use crate::ladder;
use crate::stages::{EntryRef, Stage};

/// Statistiques que l'API montre ; les autres ne servent qu'au moteur.
const PUBLIC: &[&str] =
    &["played", "wins", "draws", "losses", "points", "game_diff", "score_diff", "buchholz", "rating", "inactive"];

#[derive(Debug, Serialize)]
pub struct Standings {
    /// L'étape est terminée.
    #[serde(rename = "final")]
    pub is_final: bool,
    pub groups: Vec<Group>,
}

#[derive(Debug, Serialize)]
pub struct Group {
    pub kind: GroupKind,
    pub number: i32,
    pub rows: Vec<Row>,
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub rank: i32,
    pub entry: EntryRef,
    pub status: EntryStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    #[serde(flatten)]
    pub stats: Map<String, Value>,
}

/// Palier partagé d'un arbre : première et dernière place possibles.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Placement {
    pub from: i32,
    pub to: i32,
}

struct Line {
    group: i32,
    rank: i32,
    entry: EntryId,
    placement: Option<Placement>,
    stats: Map<String, Value>,
}

/// Groupe qui porte le classement ; celui d'un arbre est commun à ses deux tableaux.
const fn kind(stage_type: StageType) -> GroupKind {
    match stage_type {
        StageType::RoundRobin => GroupKind::Pool,
        StageType::SingleElimination | StageType::DoubleElimination => GroupKind::Winners,
        StageType::Swiss => GroupKind::Swiss,
        StageType::FfaPoints => GroupKind::Ffa,
        StageType::Ladder => GroupKind::Ladder,
    }
}

pub async fn view(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<Standings> {
    let is_final = stage.state == StageState::Completed;
    let mut lines = if is_final { stored(&mut *db, stage.id).await? } else { Vec::new() };
    if lines.is_empty() && stage.state != StageState::Pending {
        lines = compute(&mut *db, stage, ruleset).await?;
    }
    let rows = query!(
        r#"SELECT s.entry_id AS "id: EntryId", s.status AS "status: EntryStatus", e.display_name
           FROM stage_entries s JOIN entries e ON e.id = s.entry_id WHERE s.stage_id = $1"#,
        stage.id.0
    );
    let entries: HashMap<EntryId, _> =
        rows.fetch_all(db).await?.into_iter().map(|row| (row.id, (row.status, row.display_name))).collect();
    let mut groups: Vec<Group> = Vec::new();
    for mut line in lines {
        let (status, display_name) =
            entries.get(&line.entry).cloned().ok_or_else(|| Error::corrupt("participant classé hors de l'étape"))?;
        line.stats.retain(|name, _| PUBLIC.contains(&name.as_str()));
        let row = Row {
            rank: line.rank,
            entry: EntryRef { id: line.entry, display_name },
            status,
            placement: line.placement,
            stats: line.stats,
        };
        match groups.last_mut().filter(|group| group.number == line.group) {
            Some(group) => group.rows.push(row),
            None => groups.push(Group { kind: kind(stage.stage_type), number: line.group, rows: vec![row] }),
        }
    }
    Ok(Standings { is_final, groups })
}

fn int(number: u32) -> Result<i32> {
    i32::try_from(number).map_err(Error::corrupt)
}

async fn compute(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<Vec<Line>> {
    if stage.is_ladder() {
        let (standing, entries) = ladder::standings(db, stage, ruleset).await?;
        let active = standing.rows.iter().map(|row| (row, false));
        let rows = active.chain(standing.inactive.iter().map(|row| (row, true)));
        let line = |(rank, (row, inactive)): (i32, (&bracket::LadderRow, bool))| {
            let stats = json!({
                "played": row.wins + row.draws + row.losses, "wins": row.wins, "draws": row.draws, "losses": row.losses,
                "rating": row.rating, "inactive": inactive,
            });
            Line { group: 1, rank, entry: entries[row.seed.index()], placement: None, stats: object(stats) }
        };
        return Ok((1..).zip(rows).map(line).collect());
    }
    let board = Board::load(db, stage, ruleset).await?;
    let is_tree = kind(stage.stage_type) == GroupKind::Winners;
    let mut lines = Vec::new();
    for standing in board.engine.standings() {
        for row in standing.rows {
            lines.push(Line {
                group: int(standing.group)?,
                rank: int(row.rank)?,
                entry: board.entry(row.seed)?,
                placement: row
                    .placement
                    .map(|(from, to)| Ok::<_, Error>(Placement { from: int(from)?, to: int(to)? }))
                    .transpose()?,
                stats: if is_tree { Map::new() } else { object(serde_json::to_value(row.stats).map_err(Error::corrupt)?) },
            });
        }
    }
    Ok(lines)
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

async fn stored(db: &mut PgConnection, stage: StageId) -> Result<Vec<Line>> {
    let rows = query!(
        r#"SELECT g.number, t.rank, t.entry_id AS "entry: EntryId", t.placement_from, t.placement_to, t.stats
           FROM stage_standings t JOIN stage_groups g ON g.id = t.group_id WHERE t.stage_id = $1 ORDER BY g.number, t.rank"#,
        stage.0
    );
    let rows = rows.fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|row| Line {
            group: row.number,
            rank: row.rank,
            entry: row.entry,
            placement: row.placement_from.map(|from| Placement { from, to: row.placement_to.unwrap_or(from) }),
            stats: object(row.stats),
        })
        .collect())
}

/// Fige le classement ; l'étape ne change plus tant qu'elle n'est pas rouverte.
pub(crate) async fn store(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<()> {
    drop(&mut *db, stage.id).await?;
    let lines = compute(&mut *db, stage, ruleset).await?;
    let rows: Vec<Value> = lines
        .into_iter()
        .map(|line| {
            json!({
                "number": line.group, "entry": line.entry, "rank": line.rank, "from": line.placement.map(|placement| placement.from),
                "to": line.placement.map(|placement| placement.to), "stats": line.stats,
            })
        })
        .collect();
    query!(
        r#"INSERT INTO stage_standings (stage_id, group_id, entry_id, rank, placement_from, placement_to, stats)
           SELECT $1, g.id, n.entry, n.rank, n."from", n."to", n.stats
           FROM jsonb_to_recordset($3) AS n (number int, entry uuid, rank int, "from" int, "to" int, stats jsonb)
           LEFT JOIN stage_groups g ON g.stage_id = $1 AND g.kind = $2 AND g.number = n.number"#,
        stage.id.0,
        kind(stage.stage_type).as_str(),
        Json(rows) as _
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn drop(db: &mut PgConnection, stage: StageId) -> Result<()> {
    query!("DELETE FROM stage_standings WHERE stage_id = $1", stage.0).execute(db).await?;
    Ok(())
}

/// Rang de chaque participant dans l'étape close ; un palier d'arbre est partagé.
pub(crate) async fn ranks(db: &mut PgConnection, stage: StageId) -> Result<Vec<(EntryId, i32)>> {
    let rank = |line: Line| (line.entry, line.placement.map_or(line.rank, |placement| placement.from));
    Ok(stored(db, stage).await?.into_iter().map(rank).collect())
}
