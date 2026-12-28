//! Relie le moteur à la base : une étape chargée, puis l'écriture des seules différences.
//!
//! Le moteur ignore `live`, `reported` et `disputed` : pour lui, la rencontre est prête.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bracket::{
    Encounter, EntryStatus, GroupKind, Key, MatchResult, Occupant, Outcome, Seed, Snapshot, Source, Stage as Engine, StageConfig,
    StageType, State,
};
use domain::{ConflictCode, EntryId, GroupId, MatchId, MatchState, Ruleset, SlotResult, SourceType, StageId, Timestamp};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{PgConnection, query};

use crate::error::{Error, Result};
use crate::fresh;
use crate::matches::{self, Match, Slot};
use crate::stages::Stage;
use crate::tournaments::Running;

/// Étape chargée : son moteur et les lignes lues.
#[derive(Debug)]
pub(crate) struct Board {
    stage: StageId,
    stage_type: StageType,
    pub engine: Engine,
    pub matches: BTreeMap<Key, Match>,
    /// Par seed.
    entries: Vec<(EntryId, EntryStatus)>,
}

/// Contenu d'une place, à comparer avec la ligne lue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Place {
    number: i32,
    source_type: SourceType,
    source_seed: Option<i32>,
    source_match_id: Option<MatchId>,
    entry_id: Option<EntryId>,
    score: Option<i32>,
    result: Option<SlotResult>,
    rank: Option<i32>,
    forfeited: bool,
    auto_forfeit: bool,
}

#[derive(Serialize)]
struct PlaceRow {
    match_id: MatchId,
    #[serde(flatten)]
    place: Place,
}

#[derive(Serialize)]
struct NewMatch {
    id: MatchId,
    group_id: GroupId,
    key: String,
    round: u32,
    position: u32,
    best_of: u32,
    state: &'static str,
    outcome: Option<Outcome>,
}

#[derive(Serialize)]
struct ChangedMatch {
    id: MatchId,
    state: MatchState,
    outcome: Option<Outcome>,
    /// La rencontre se rejoue : ses scores disparaissent.
    replayed: bool,
    /// Ses participants changent.
    moved: bool,
}

impl From<&Slot> for Place {
    fn from(slot: &Slot) -> Self {
        Self {
            number: slot.number,
            source_type: slot.source.kind,
            source_seed: slot.source.seed,
            source_match_id: slot.source.match_id,
            entry_id: slot.entry.as_ref().map(|entry| entry.id),
            score: slot.score,
            result: slot.result,
            rank: slot.rank,
            forfeited: slot.forfeited,
            auto_forfeit: slot.auto_forfeit,
        }
    }
}

fn int<T>(number: T) -> Result<i32>
where
    i32: TryFrom<T, Error: ToString>,
{
    i32::try_from(number).map_err(Error::corrupt)
}

const fn state(state: State) -> MatchState {
    match state {
        State::Pending => MatchState::Pending,
        State::Ready => MatchState::Ready,
        State::Completed(_) => MatchState::Completed,
        State::Cancelled => MatchState::Cancelled,
    }
}

/// La base range tous les heats dans un groupe.
const fn group(key: Key) -> (GroupKind, u32) {
    (key.kind, key.group)
}

impl Board {
    pub async fn load(db: &mut PgConnection, stage: &Stage, ruleset: &Ruleset) -> Result<Self> {
        let rows = query!(
            r#"SELECT s.entry_id AS "entry!: EntryId", s.status AS "status!: EntryStatus", g.number AS "pool?"
               FROM stage_entries s LEFT JOIN stage_groups g ON g.id = s.group_id WHERE s.stage_id = $1 ORDER BY s.seed"#,
            stage.id.0
        )
        .fetch_all(&mut *db)
        .await?;
        let mut pools: BTreeMap<i32, Vec<Seed>> = BTreeMap::new();
        for (seed, row) in Seed::all(rows.len()).zip(&rows) {
            if let Some(pool) = row.pool {
                pools.entry(pool).or_default().push(seed);
            }
        }
        let entries: Vec<_> = rows.into_iter().map(|row| (row.entry, row.status)).collect();
        let config = stage.config()?;
        let matches = matches::of_stage(db, stage.id).await?;
        let engine = if matches.is_empty() {
            Engine::new(&config, entries.len(), ruleset.rules())?
        } else {
            Self::restore(&config, ruleset, &entries, &matches, pools.into_values().collect())?
        };
        let matches = matches.into_iter().map(|m| (m.key, m)).collect();
        Ok(Self { stage: stage.id, stage_type: stage.stage_type, engine, matches, entries })
    }

    fn restore(
        config: &StageConfig,
        ruleset: &Ruleset,
        entries: &[(EntryId, EntryStatus)],
        matches: &[Match],
        pools: Vec<Vec<Seed>>,
    ) -> Result<Engine> {
        let seeds: HashMap<EntryId, Seed> = entries.iter().map(|(entry, _)| *entry).zip(Seed::all(entries.len())).collect();
        let mut withdrawn: BTreeMap<Seed, BTreeSet<Key>> = Seed::all(entries.len())
            .zip(entries)
            .filter(|(_, (_, status))| *status == EntryStatus::Withdrawn)
            .map(|(seed, _)| (seed, BTreeSet::new()))
            .collect();
        let mut encounters = Vec::with_capacity(matches.len());
        for m in matches {
            let sources: Vec<Source> = m.slots.iter().map(|slot| source(slot, &seeds)).collect::<Result<_>>()?;
            encounters.push(Encounter::new(m.key, m.best_of.unsigned_abs(), sources));
            if !matches!(m.state, MatchState::Completed | MatchState::Cancelled) {
                continue;
            }
            for slot in m.slots.iter().filter(|slot| !slot.auto_forfeit) {
                let seed = slot.entry.as_ref().and_then(|entry| seeds.get(&entry.id));
                if let Some(over) = seed.and_then(|seed| withdrawn.get_mut(seed)) {
                    over.insert(m.key);
                }
            }
        }
        let results = matches.iter().filter_map(|m| Some((m.key, m.result()?))).collect();
        Ok(Engine::restore(config, entries.len(), ruleset.rules(), Snapshot { encounters, results, withdrawn, pools })?)
    }

    pub fn entry(&self, seed: Seed) -> Result<EntryId> {
        self.entries.get(seed.index()).map(|(entry, _)| *entry).ok_or_else(|| Error::corrupt("seed étranger à l'étape"))
    }

    pub fn seed(&self, entry: EntryId) -> Option<Seed> {
        self.entries.iter().position(|(known, _)| *known == entry).map(Seed::from_index)
    }

    /// Refuse un changement en amont d'une rencontre en cours ; le moteur refuse déjà s'il y a un résultat.
    pub fn require_idle(&self, key: Key) -> Result<()> {
        let underway = |key: &Key| self.matches.get(key).is_some_and(|m| m.state.is_underway());
        if self.engine.dependents(key).iter().any(underway) { Err(ConflictCode::DownstreamStarted.into()) } else { Ok(()) }
    }

    /// Écrit ce qui a changé depuis la lecture. `at` : fin des rencontres qui se terminent, maintenant par défaut.
    pub async fn save(self, db: &mut PgConnection, _tournament: Running<'_>, at: Option<Timestamp>) -> Result<()> {
        let groups = self.save_groups(&mut *db).await?;
        let snapshot = self.engine.snapshot();
        let mut ids: HashMap<Key, MatchId> = self.matches.iter().map(|(key, m)| (*key, m.id)).collect();
        let mut created = Vec::new();
        for encounter in self.engine.encounters() {
            let key = encounter.key;
            if self.matches.contains_key(&key) {
                continue;
            }
            let id = fresh();
            ids.insert(key, id);
            created.push(NewMatch {
                id,
                group_id: *groups.get(&group(key)).ok_or_else(|| Error::corrupt("groupe absent"))?,
                key: key.to_string(),
                round: key.round,
                position: key.position,
                best_of: encounter.best_of,
                state: encounter.state.as_str(),
                outcome: encounter.state.outcome(),
            });
        }
        let (mut changed, mut changed_places, mut new_places) = (Vec::new(), Vec::new(), Vec::new());
        for encounter in self.engine.encounters() {
            let match_id = *ids.get(&encounter.key).ok_or_else(|| Error::corrupt("rencontre absente"))?;
            let places = self.places(encounter, &snapshot, &ids)?;
            let rows = places.iter().map(|place| PlaceRow { match_id, place: *place });
            match self.matches.get(&encounter.key) {
                None => new_places.extend(rows),
                Some(known) => {
                    if let Some(change) = compare(known, encounter, &places) {
                        let before: Vec<Place> = known.slots.iter().map(Place::from).collect();
                        changed_places.extend(rows.filter(|row| change.moved || !before.contains(&row.place)));
                        changed.push(change);
                    }
                }
            }
        }
        if !changed.is_empty() {
            update(&mut *db, &changed, &changed_places, at).await?;
        }
        if !created.is_empty() {
            insert(&mut *db, self.stage, &created, &new_places, at).await?;
        }
        self.save_status(db).await
    }

    async fn save_groups(&self, db: &mut PgConnection) -> Result<HashMap<(GroupKind, u32), GroupId>> {
        let rows = query!(
            r#"SELECT id AS "id: GroupId", kind AS "kind: GroupKind", number FROM stage_groups WHERE stage_id = $1"#,
            self.stage.0
        );
        let rows = rows.fetch_all(&mut *db).await?;
        let mut groups: HashMap<_, GroupId> =
            rows.into_iter().map(|row| ((row.kind, row.number.unsigned_abs()), row.id)).collect();
        for encounter in self.engine.encounters() {
            let key = group(encounter.key);
            if groups.contains_key(&key) {
                continue;
            }
            let id: GroupId = fresh();
            query!(
                "INSERT INTO stage_groups (id, stage_id, kind, number) VALUES ($1, $2, $3, $4)",
                id.0,
                self.stage.0,
                key.0.as_str(),
                int(key.1)?
            )
            .execute(&mut *db)
            .await?;
            groups.insert(key, id);
        }
        // Chaque participant garde sa poule, même sans rencontre.
        if self.matches.is_empty() {
            for (number, pool) in (1..).zip(self.engine.snapshot().pools) {
                let entries: Vec<EntryId> = pool.into_iter().map(|seed| self.entry(seed)).collect::<Result<_>>()?;
                query!(
                    "UPDATE stage_entries SET group_id = $1 WHERE stage_id = $2 AND entry_id = ANY ($3)",
                    groups.get(&(GroupKind::Pool, number)).map(|id| id.0),
                    self.stage.0,
                    &entries as _
                )
                .execute(&mut *db)
                .await?;
            }
        }
        Ok(groups)
    }

    fn places(&self, encounter: &Encounter, snapshot: &Snapshot, ids: &HashMap<Key, MatchId>) -> Result<Vec<Place>> {
        let done = encounter.state.is_completed();
        let forfeits: &[u32] = match snapshot.results.get(&encounter.key) {
            Some(MatchResult::Forfeit(slots)) => slots,
            _ => &[],
        };
        let place = |(number, slot): (u32, &bracket::Slot)| {
            let seed = slot.occupant.entry();
            // Retiré, sans que cette rencontre ait été acquise avant son départ.
            let gone = seed.and_then(|seed| snapshot.withdrawn.get(&seed)).is_some_and(|over| !over.contains(&encounter.key))
                && (done || encounter.state == State::Ready);
            let (source_type, source_seed) = match slot.source {
                Source::Seed(number) => (SourceType::Seed, Some(int(number)?)),
                Source::Winner(_) => (SourceType::Winner, None),
                Source::Loser(_) => (SourceType::Loser, None),
                Source::Entry(_) => (SourceType::Entry, None),
                Source::Empty => (SourceType::Empty, None),
            };
            Ok(Place {
                number: int(number)?,
                source_type,
                source_seed,
                source_match_id: slot.source.feeder().and_then(|key| ids.get(&key)).copied(),
                entry_id: seed.map(|seed| self.entry(seed)).transpose()?,
                score: slot.score.filter(|_| done).map(int).transpose()?,
                result: seed.filter(|_| done).and_then(|seed| result(encounter, seed)),
                rank: slot.rank.map(int).transpose()?,
                forfeited: gone || (done && forfeits.contains(&number)),
                auto_forfeit: gone,
            })
        };
        (1..).zip(&encounter.slots).map(place).collect()
    }

    async fn save_status(&self, db: &mut PgConnection) -> Result<()> {
        let (mut entries, mut statuses) = (Vec::new(), Vec::new());
        for (seed, status) in Seed::all(self.entries.len()).zip(self.statuses()) {
            let (entry, before) = self.entries[seed.index()];
            if status != before {
                entries.push(entry);
                statuses.push(status.to_string());
            }
        }
        if !entries.is_empty() {
            query!(
                "UPDATE stage_entries e SET status = n.status FROM unnest($2::uuid[], $3::text[]) AS n (id, status)
                 WHERE e.stage_id = $1 AND e.entry_id = n.id",
                self.stage.0,
                &entries as _,
                &statuses
            )
            .execute(db)
            .await?;
        }
        Ok(())
    }

    /// Statut de chaque participant, par seed.
    fn statuses(&self) -> Vec<EntryStatus> {
        let mut statuses = match self.stage_type {
            StageType::Swiss => {
                let mut statuses = vec![EntryStatus::Active; self.entries.len()];
                for row in self.engine.standings().iter().flat_map(|standing| &standing.rows) {
                    statuses[row.seed.index()] = row.status.unwrap_or(EntryStatus::Active);
                }
                statuses
            }
            StageType::FfaPoints => self.last_round_only(),
            StageType::SingleElimination | StageType::DoubleElimination => self.still_in_the_tree(),
            StageType::RoundRobin | StageType::Ladder => vec![EntryStatus::Active; self.entries.len()],
        };
        for seed in Seed::all(self.entries.len()).filter(|seed| self.engine.is_withdrawn(*seed)) {
            statuses[seed.index()] = EntryStatus::Withdrawn;
        }
        statuses
    }

    /// FFA : éliminé s'il manque au dernier tour créé.
    fn last_round_only(&self) -> Vec<EntryStatus> {
        let last = self.engine.round();
        let mut statuses = vec![if last == 0 { EntryStatus::Active } else { EntryStatus::Eliminated }; self.entries.len()];
        for seed in self.engine.encounters().iter().filter(|encounter| encounter.key.round == last).flat_map(Encounter::present) {
            statuses[seed.index()] = EntryStatus::Active;
        }
        statuses
    }

    /// Arbre : éliminé après une défaite, sans autre rencontre à jouer.
    fn still_in_the_tree(&self) -> Vec<EntryStatus> {
        let mut open = vec![false; self.entries.len()];
        let mut lost = vec![false; self.entries.len()];
        for encounter in self.engine.encounters() {
            for seed in encounter.present() {
                if encounter.state.is_over() {
                    lost[seed.index()] = encounter.state.is_completed() && !encounter.winner.is(seed);
                } else {
                    open[seed.index()] = true;
                }
            }
        }
        let status = |(open, lost): (bool, bool)| if lost && !open { EntryStatus::Eliminated } else { EntryStatus::Active };
        open.into_iter().zip(lost).map(status).collect()
    }
}

fn source(slot: &Slot, seeds: &HashMap<EntryId, Seed>) -> Result<Source> {
    let incomplete = || Error::corrupt("place dont la source est incomplète");
    let feeder = || slot.source.match_key.as_ref().ok_or_else(incomplete)?.parse::<Key>().map_err(Error::corrupt);
    Ok(match slot.source.kind {
        SourceType::Seed => Source::Seed(slot.source.seed.ok_or_else(incomplete)?.unsigned_abs()),
        SourceType::Winner => Source::Winner(feeder()?),
        SourceType::Loser => Source::Loser(feeder()?),
        SourceType::Entry => {
            Source::Entry(slot.entry.as_ref().and_then(|entry| seeds.get(&entry.id)).copied().ok_or_else(incomplete)?)
        }
        SourceType::Empty => Source::Empty,
    })
}

fn result(encounter: &Encounter, seed: Seed) -> Option<SlotResult> {
    if encounter.key.kind == GroupKind::Ffa || encounter.state.outcome() == Some(Outcome::Bye) {
        return None;
    }
    Some(match encounter.winner {
        Occupant::Entry(winner) if winner == seed => SlotResult::Win,
        Occupant::Unknown => SlotResult::Draw,
        Occupant::Entry(_) | Occupant::Empty => SlotResult::Loss,
    })
}

/// Ce qui change pour une rencontre déjà en base ; `None` : rien.
fn compare(known: &Match, encounter: &Encounter, places: &[Place]) -> Option<ChangedMatch> {
    let occupants = |places: &[Place]| places.iter().map(|place| place.entry_id).collect::<Vec<_>>();
    let before: Vec<Place> = known.slots.iter().map(Place::from).collect();
    let moved = occupants(&before) != occupants(places);
    let new_state =
        if encounter.state == State::Ready && !moved && known.state.is_open() { known.state } else { state(encounter.state) };
    let outcome = encounter.state.outcome();
    let same = before == places && new_state == known.state && outcome == known.outcome;
    (!same).then(|| ChangedMatch {
        id: known.id,
        state: new_state,
        outcome,
        replayed: new_state != known.state && new_state != MatchState::Completed,
        moved,
    })
}

async fn update(db: &mut PgConnection, matches: &[ChangedMatch], places: &[PlaceRow], at: Option<Timestamp>) -> Result<()> {
    query!(
        "UPDATE matches m SET state = n.state, outcome = n.outcome, version = m.version + 1, updated_at = now(),
                completed_at = CASE WHEN n.state <> 'completed' THEN NULL WHEN m.state = 'completed' THEN m.completed_at
                                    ELSE COALESCE($2::timestamptz, now()) END,
                started_at = CASE WHEN n.replayed THEN NULL ELSE m.started_at END
         FROM jsonb_to_recordset($1) AS n (id uuid, state text, outcome text, replayed boolean) WHERE m.id = n.id",
        Json(matches) as _,
        at.map(|at| at.0)
    )
    .execute(&mut *db)
    .await?;
    let ids = |keep: fn(&ChangedMatch) -> bool| -> Vec<MatchId> { matches.iter().filter(|m| keep(m)).map(|m| m.id).collect() };
    let replayed = ids(|m| m.replayed);
    if !replayed.is_empty() {
        query!("DELETE FROM match_games WHERE match_id = ANY ($1)", &replayed as _).execute(&mut *db).await?;
        query!("DELETE FROM score_reports WHERE match_id = ANY ($1)", &replayed as _).execute(&mut *db).await?;
    }
    let moved = ids(|m| m.moved);
    if !moved.is_empty() {
        query!("DELETE FROM match_vetoes WHERE match_id = ANY ($1)", &moved as _).execute(&mut *db).await?;
        // Libère les places avant de les remplir : deux participants peuvent s'échanger.
        query!(
            "UPDATE match_slots SET entry_id = NULL WHERE match_id = ANY ($1) AND source_type IN ('seed', 'winner', 'loser')",
            &moved as _
        )
        .execute(&mut *db)
        .await?;
    }
    query!(
        "UPDATE match_slots p SET source_type = n.source_type, source_seed = n.source_seed, source_match_id = n.source_match_id,
                entry_id = n.entry_id, score = n.score, result = n.result, rank = n.rank, forfeited = n.forfeited, auto_forfeit = n.auto_forfeit
         FROM jsonb_to_recordset($1) AS n (match_id uuid, number int, source_type text, source_seed int, source_match_id uuid, entry_id uuid,
                                           score int, result text, rank int, forfeited boolean, auto_forfeit boolean)
         WHERE p.match_id = n.match_id AND p.number = n.number",
        Json(places) as _
    )
    .execute(db)
    .await?;
    Ok(())
}

async fn insert(
    db: &mut PgConnection,
    stage: StageId,
    matches: &[NewMatch],
    places: &[PlaceRow],
    at: Option<Timestamp>,
) -> Result<()> {
    query!(
        "INSERT INTO matches (id, stage_id, group_id, key, round, position, best_of, state, outcome, completed_at)
         SELECT n.id, $1, n.group_id, n.key, n.round, n.position, n.best_of, n.state, n.outcome,
                CASE WHEN n.state = 'completed' THEN COALESCE($3::timestamptz, now()) END
         FROM jsonb_to_recordset($2) AS n (id uuid, group_id uuid, key text, round int, position int, best_of int, state text, outcome text)",
        stage.0,
        Json(matches) as _,
        at.map(|at| at.0)
    )
    .execute(&mut *db)
    .await?;
    query!(
        "INSERT INTO match_slots (match_id, stage_id, number, source_type, source_seed, source_match_id, entry_id, score, result, rank,
                                  forfeited, auto_forfeit)
         SELECT n.match_id, $1, n.number, n.source_type, n.source_seed, n.source_match_id, n.entry_id, n.score, n.result, n.rank,
                n.forfeited, n.auto_forfeit
         FROM jsonb_to_recordset($2) AS n (match_id uuid, number int, source_type text, source_seed int, source_match_id uuid, entry_id uuid,
                                           score int, result text, rank int, forfeited boolean, auto_forfeit boolean)",
        stage.0,
        Json(places) as _
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Revient à une étape sans rencontre.
pub(crate) async fn clear(db: &mut PgConnection, stage: StageId) -> Result<()> {
    query!(
        "UPDATE stage_entries SET group_id = NULL, status = CASE status WHEN 'withdrawn' THEN status ELSE 'active' END WHERE stage_id = $1",
        stage.0
    )
    .execute(&mut *db)
    .await?;
    query!("DELETE FROM stage_groups WHERE stage_id = $1", stage.0).execute(db).await?;
    Ok(())
}

/// Retire les rencontres d'un tour.
pub(crate) async fn drop_round(db: &mut PgConnection, stage: StageId, round: i32) -> Result<()> {
    query!("DELETE FROM matches WHERE stage_id = $1 AND round = $2", stage.0, round).execute(db).await?;
    Ok(())
}
