use bracket::{EntryStatus, Qualification, StageConfig, StageType};
use domain::{
    ConflictCode, EntryId, Refusal, Ruleset, StageId, StageSpec, StageState, TournamentId, TournamentState, check_stage,
    check_stages,
};
use rand::seq::SliceRandom as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::error::{Error, Result, found};
use crate::tournaments::{NotStarted, Tournament};
use crate::{Locked, fresh};

#[derive(Clone, Debug)]
pub struct Stage {
    pub id: StageId,
    pub tournament_id: TournamentId,
    pub position: i32,
    pub name: String,
    pub stage_type: StageType,
    pub config: Value,
    pub qualification: Option<Value>,
    pub state: StageState,
    pub version: i32,
    pub entry_count: i64,
}

#[derive(Debug, Serialize)]
pub struct StageView {
    pub id: StageId,
    pub tournament_id: TournamentId,
    pub position: i32,
    pub name: String,
    #[serde(rename = "type")]
    pub stage_type: StageType,
    /// Valeurs par défaut comprises.
    pub config: Value,
    pub qualification: Option<Value>,
    pub state: StageState,
    pub version: i32,
}

/// Participant cité par une autre ressource.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntryRef {
    pub id: EntryId,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
pub struct Seeded {
    pub seed: i32,
    pub entry: EntryRef,
}

/// Ordre des seeds : donné, ou tiré au sort.
#[derive(Debug, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum SeedOrder {
    Manual { entry_ids: Vec<EntryId> },
    Random,
}

impl SeedOrder {
    /// Range exactement ces participants.
    pub(crate) fn arrange(self, mut entries: Vec<EntryId>) -> Result<Vec<EntryId>, Refusal> {
        match self {
            Self::Random => {
                entries.shuffle(&mut rand::rng());
                Ok(entries)
            }
            Self::Manual { entry_ids } => {
                let (mut wanted, mut known) = (entry_ids.clone(), entries);
                wanted.sort_unstable();
                known.sort_unstable();
                if wanted == known {
                    Ok(entry_ids)
                } else {
                    Err(Refusal::field("/entry_ids", "Donner chaque participant, une seule fois."))
                }
            }
        }
    }
}

macro_rules! select {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            Stage,
            r#"SELECT s.id AS "id: _", s.tournament_id AS "tournament_id: _", s.position, s.name, s.type AS "stage_type: _", s.config,
                      s.qualification, s.state AS "state: _", s.version,
                      (SELECT count(*) FROM stage_entries e WHERE e.stage_id = s.id) AS "entry_count!"
               FROM stages s "# + $tail,
            $($arg),*
        )
    };
}

pub async fn get(db: &mut PgConnection, id: StageId) -> Result<Stage> {
    found(select!("WHERE s.id = $1", id.0).fetch_optional(db).await?)
}

pub(crate) async fn of_tournament(db: &mut PgConnection, id: TournamentId) -> Result<Vec<Stage>> {
    Ok(select!("WHERE s.tournament_id = $1 ORDER BY s.position", id.0).fetch_all(db).await?)
}

/// Étapes non closes où figure ce participant.
pub(crate) async fn open_for(db: &mut PgConnection, entry: EntryId) -> Result<Vec<Stage>> {
    let rows = select!(
        "JOIN stage_entries x ON x.stage_id = s.id WHERE x.entry_id = $1 AND s.state <> 'completed' ORDER BY s.position",
        entry.0
    );
    Ok(rows.fetch_all(db).await?)
}

/// Ladder en cours, qui accepte des inscriptions après le démarrage.
pub(crate) async fn open_ladder(db: &mut PgConnection, tournament: &Tournament) -> Result<Option<Stage>> {
    if tournament.state != TournamentState::InProgress {
        return Ok(None);
    }
    let row = select!("WHERE s.tournament_id = $1 AND s.type = 'ladder' AND s.state IN ('ready', 'running')", tournament.id.0);
    Ok(row.fetch_optional(db).await?)
}

pub async fn tournament_of(db: &mut PgConnection, id: StageId) -> Result<TournamentId> {
    found(query_scalar!("SELECT tournament_id FROM stages WHERE id = $1", id.0).fetch_optional(db).await?).map(TournamentId)
}

pub(crate) async fn neighbour(db: &mut PgConnection, stage: &Stage, offset: i32) -> Result<Option<Stage>> {
    let row = select!("WHERE s.tournament_id = $1 AND s.position = $2", stage.tournament_id.0, stage.position + offset);
    Ok(row.fetch_optional(db).await?)
}

impl Stage {
    pub(crate) fn config(&self) -> Result<StageConfig> {
        Ok(StageConfig::parse(self.stage_type, &self.config)?)
    }

    pub(crate) fn rule(&self) -> Result<Qualification> {
        Qualification::deserialize(self.qualification.as_ref().unwrap_or(&json!({}))).map_err(Error::corrupt)
    }

    pub(crate) fn is_ladder(&self) -> bool {
        self.stage_type == StageType::Ladder
    }

    pub(crate) fn require_open(&self) -> Result<()> {
        match self.state {
            StageState::Pending => Err(ConflictCode::InvalidTransition.because("L'étape n'est pas générée.").into()),
            StageState::Completed => Err(ConflictCode::StageComplete.into()),
            StageState::Ready | StageState::Running => Ok(()),
        }
    }

    pub(crate) fn into_spec(self) -> StageSpec {
        StageSpec { name: self.name, stage_type: self.stage_type, config: self.config, qualification: self.qualification }
    }

    pub fn view(self, ruleset: &Ruleset) -> Result<StageView> {
        let parsed = self.config()?;
        let mut config = parsed.completed(ruleset.rules());
        if let StageConfig::Swiss(swiss) = &parsed
            && swiss.rounds.is_none()
            && swiss.wins_to_advance.is_none()
            && self.state != StageState::Pending
        {
            // L'effectif fixe le nombre de tours à la génération.
            config["rounds"] = json!(self.entry_count.max(2).unsigned_abs().next_power_of_two().ilog2());
        }
        Ok(StageView {
            id: self.id,
            tournament_id: self.tournament_id,
            position: self.position,
            name: self.name,
            stage_type: self.stage_type,
            config,
            qualification: self.qualification,
            state: self.state,
            version: self.version,
        })
    }
}

pub async fn view(db: &mut PgConnection, id: StageId) -> Result<StageView> {
    let stage = get(&mut *db, id).await?;
    let ruleset = query_scalar!("SELECT ruleset FROM tournaments WHERE id = $1", stage.tournament_id.0).fetch_one(db).await?;
    stage.view(&Ruleset::deserialize(&ruleset).map_err(Error::corrupt)?)
}

pub(crate) async fn insert(db: &mut PgConnection, tournament: TournamentId, position: i32, spec: &StageSpec) -> Result<StageId> {
    let id: StageId = fresh();
    query!(
        "INSERT INTO stages (id, tournament_id, position, name, type, config, qualification) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        id.0,
        tournament.0,
        position,
        spec.name,
        spec.stage_type.as_str(),
        spec.config,
        spec.qualification
    )
    .execute(db)
    .await?;
    Ok(id)
}

/// Ajoute une étape à la fin.
///
/// Avant le démarrage, seule l'étape reçue est contrôlée : en ajouter une puis régler la
/// qualification de la précédente demande deux requêtes. La suite entière l'est à l'ouverture des
/// inscriptions et au démarrage.
pub async fn create(db: &mut PgConnection, tournament: NotStarted<'_>, spec: &StageSpec) -> Result<StageId> {
    check_stage(spec, &tournament.ruleset, "")?;
    let last =
        query_scalar!("SELECT max(position) FROM stages WHERE tournament_id = $1", tournament.id.0).fetch_one(&mut *db).await?;
    insert(db, tournament.id, last.unwrap_or(0) + 1, spec).await
}

/// Remplace une étape encore `pending`, même pendant le tournoi.
pub async fn replace(db: &mut PgConnection, tournament: &Locked<Tournament>, stage: &Stage, spec: StageSpec) -> Result<()> {
    if stage.state != StageState::Pending || tournament.state.is_over() {
        return Err(ConflictCode::StageLocked.into());
    }
    query!(
        "UPDATE stages SET name = $2, type = $3, config = $4, qualification = $5, version = version + 1, updated_at = now() WHERE id = $1",
        stage.id.0,
        spec.name,
        spec.stage_type.as_str(),
        spec.config,
        spec.qualification
    )
    .execute(&mut *db)
    .await?;
    if tournament.state == TournamentState::InProgress {
        let specs: Vec<_> = of_tournament(db, tournament.id).await?.into_iter().map(Stage::into_spec).collect();
        check_stages(specs.iter(), &tournament.ruleset)?;
    } else {
        check_stage(&spec, &tournament.ruleset, "")?;
    }
    Ok(())
}

pub async fn delete(db: &mut PgConnection, tournament: NotStarted<'_>, stage: &Stage) -> Result<()> {
    query!("DELETE FROM stages WHERE id = $1", stage.id.0).execute(&mut *db).await?;
    query!(
        "UPDATE stages SET position = position - 1, version = version + 1, updated_at = now() WHERE tournament_id = $1 AND position > $2",
        tournament.id.0,
        stage.position
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn set_state(db: &mut PgConnection, id: StageId, state: StageState) -> Result<()> {
    query!("UPDATE stages SET state = $2, version = version + 1, updated_at = now() WHERE id = $1", id.0, state.as_str())
        .execute(db)
        .await?;
    Ok(())
}

/// Une étape prête devient `running` avec sa première rencontre.
pub(crate) async fn mark_running(db: &mut PgConnection, id: StageId) -> Result<()> {
    query!(
        "UPDATE stages SET state = 'running', version = version + 1, updated_at = now() WHERE id = $1 AND state = 'ready'",
        id.0
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn touch(db: &mut PgConnection, id: StageId) -> Result<()> {
    query!("UPDATE stages SET version = version + 1, updated_at = now() WHERE id = $1", id.0).execute(db).await?;
    Ok(())
}

// ── Seeds ───────────────────────────────────────────────────────────────────

/// Seeds d'une étape. Avant sa génération, un participant retiré n'y figure plus.
pub async fn seeds(db: &mut PgConnection, id: StageId) -> Result<Vec<Seeded>> {
    let rows = query!(
        r#"SELECT s.seed, e.id AS "id: EntryId", e.display_name FROM stage_entries s JOIN entries e ON e.id = s.entry_id
           JOIN stages x ON x.id = s.stage_id
           WHERE s.stage_id = $1 AND (s.status <> 'withdrawn' OR x.state <> 'pending') ORDER BY s.seed"#,
        id.0
    );
    let rows = rows.fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|row| Seeded { seed: row.seed, entry: EntryRef { id: row.id, display_name: row.display_name } })
        .collect())
}

/// Change l'ordre des participants d'une étape `pending`.
pub async fn reorder(db: &mut PgConnection, tournament: &Locked<Tournament>, stage: &Stage, order: SeedOrder) -> Result<()> {
    if stage.state != StageState::Pending || tournament.state.is_over() {
        return Err(ConflictCode::StageLocked.into());
    }
    let entries = active_entries(&mut *db, stage.id).await?;
    if entries.is_empty() {
        return Err(ConflictCode::StageNotComplete.because("Les participants de cette étape ne sont pas encore connus.").into());
    }
    write_entries(db, stage, order.arrange(entries)?).await
}

/// Participants encore en jeu, par seed.
pub(crate) async fn active_entries(db: &mut PgConnection, id: StageId) -> Result<Vec<EntryId>> {
    let rows = query_scalar!(
        r#"SELECT entry_id AS "id: EntryId" FROM stage_entries WHERE stage_id = $1 AND status <> 'withdrawn' ORDER BY seed"#,
        id.0
    );
    Ok(rows.fetch_all(db).await?)
}

/// Remplace les participants d'une étape. Un participant retiré avant la génération reste en fin
/// de liste : sa disqualification peut encore être annulée.
pub(crate) async fn write_entries(db: &mut PgConnection, stage: &Stage, mut entries: Vec<EntryId>) -> Result<()> {
    let withdrawn = query_scalar!(
        r#"SELECT entry_id AS "id: EntryId" FROM stage_entries WHERE stage_id = $1 AND status = 'withdrawn' ORDER BY seed"#,
        stage.id.0
    )
    .fetch_all(&mut *db)
    .await?;
    let active = entries.len();
    let gone: Vec<EntryId> = withdrawn.into_iter().filter(|entry| !entries.contains(entry)).collect();
    entries.extend(gone);
    query!("DELETE FROM stage_entries WHERE stage_id = $1", stage.id.0).execute(&mut *db).await?;
    query!(
        "INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed, status)
         SELECT $1, n.id, $2, n.seed, CASE WHEN n.seed <= $4 THEN 'active' ELSE 'withdrawn' END
         FROM unnest($3::uuid[]) WITH ORDINALITY AS n (id, seed)",
        stage.id.0,
        stage.tournament_id.0,
        &entries as _,
        i64::try_from(active).map_err(Error::corrupt)?
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Une étape en cours a-t-elle été générée sans ce participant, qui devait la jouer ? C'est la première, ou il était
/// qualifié par la précédente.
pub(crate) async fn excludes(db: &mut PgConnection, entry: EntryId) -> Result<bool> {
    let excluded = query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM stages s JOIN entries e ON e.tournament_id = s.tournament_id
         WHERE e.id = $1 AND s.state IN ('ready', 'running') AND (s.position = 1 OR EXISTS (
             SELECT 1 FROM stage_entries q JOIN stages p ON p.id = q.stage_id
             WHERE p.tournament_id = s.tournament_id AND p.position = s.position - 1 AND q.entry_id = e.id AND q.status = 'advanced'))) AS "excluded!""#,
        entry.0
    );
    Ok(excluded.fetch_one(db).await?)
}

/// Remet dans la liste, comme retirés, les disqualifiés d'avant la génération : ils peuvent de nouveau être réintégrés.
pub(crate) async fn recall_excluded(db: &mut PgConnection, id: StageId) -> Result<()> {
    query!(
        "INSERT INTO stage_entries (stage_id, entry_id, tournament_id, seed, status)
         SELECT s.id, e.id, e.tournament_id,
                (SELECT COALESCE(max(seed), 0) FROM stage_entries WHERE stage_id = s.id) + row_number() OVER (ORDER BY e.seed NULLS LAST, e.created_at, e.id),
                'withdrawn'
         FROM stages s JOIN entries e ON e.tournament_id = s.tournament_id AND e.state = 'disqualified'
         WHERE s.id = $1 AND NOT EXISTS (SELECT 1 FROM stage_entries x WHERE x.stage_id = s.id AND x.entry_id = e.id) AND (s.position = 1 OR EXISTS (
             SELECT 1 FROM stage_entries q JOIN stages p ON p.id = q.stage_id
             WHERE p.tournament_id = s.tournament_id AND p.position = s.position - 1 AND q.entry_id = e.id AND q.status = 'advanced'))",
        id.0
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn clear_entries(db: &mut PgConnection, id: StageId) -> Result<()> {
    query!("DELETE FROM stage_entries WHERE stage_id = $1", id.0).execute(db).await?;
    Ok(())
}

pub(crate) async fn set_status(db: &mut PgConnection, stage: StageId, entry: EntryId, status: EntryStatus) -> Result<()> {
    query!("UPDATE stage_entries SET status = $3 WHERE stage_id = $1 AND entry_id = $2", stage.0, entry.0, status.as_str())
        .execute(db)
        .await?;
    Ok(())
}
