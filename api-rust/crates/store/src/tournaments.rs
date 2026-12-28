use std::ops::Deref;

use domain::{
    AccountId, ConflictCode, GameId, GlobalRole, Identity, Participation, PresetId, Refusal, RegistrationMode, Ruleset,
    StaffRole, StageId, Timestamp, TournamentId, TournamentState, check_stages, slug,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Connection as _, PgConnection, query, query_as, query_scalar};

use crate::error::{Error, Result, found};
use crate::games::Game;
use crate::page::{Page, Paging, pattern};
use crate::players::PlayerRef;
use crate::stages::{self, StageView};
use crate::{Locked, deadlines, fresh, games, nullable, presets};

/// Ce que les règles demandent de savoir d'un tournoi, vu par une personne donnée.
#[derive(Clone, Debug)]
pub struct Tournament {
    pub id: TournamentId,
    pub game_id: GameId,
    pub participation: Participation,
    pub ruleset: Ruleset,
    pub capacity: Option<i32>,
    pub registration_mode: RegistrationMode,
    pub state: TournamentState,
    pub check_in: Option<CheckIn>,
    pub version: i32,
    /// Rôle de la personne ; `tournament_admin` et `admin` ont celui de propriétaire partout.
    pub role: Option<StaffRole>,
    raw_ruleset: Value,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CheckIn {
    pub opens_at: Timestamp,
    pub closes_at: Timestamp,
}

/// Tournoi verrouillé et en cours : exigé pour toucher aux étapes et aux rencontres.
#[derive(Clone, Copy, Debug)]
pub struct Running<'a>(&'a Locked<Tournament>);

impl Deref for Running<'_> {
    type Target = Tournament;
    fn deref(&self) -> &Tournament {
        self.0
    }
}

/// Tournoi verrouillé et pas encore démarré : exigé pour toucher aux seeds et à la suite d'étapes.
#[derive(Clone, Copy, Debug)]
pub struct NotStarted<'a>(&'a Locked<Tournament>);

impl Deref for NotStarted<'_> {
    type Target = Tournament;
    fn deref(&self) -> &Tournament {
        self.0
    }
}

impl Tournament {
    #[must_use]
    pub fn grants(&self, needed: StaffRole) -> bool {
        self.role.is_some_and(|role| role.covers(needed))
    }

    pub fn require(&self, needed: StaffRole) -> Result<(), Refusal> {
        if self.grants(needed) { Ok(()) } else { Err(Refusal::Forbidden) }
    }

    /// Ruleset après la modification : `null` retire un réglage (RFC 7396).
    #[must_use]
    pub fn merged_ruleset(&self, change: &Change) -> Value {
        let mut merged = self.raw_ruleset.clone();
        if let (Some(merged), Some(Value::Object(ruleset))) = (merged.as_object_mut(), &change.ruleset) {
            merged.extend(ruleset.clone());
            merged.retain(|_, value| !value.is_null());
        }
        merged
    }
}

impl Locked<Tournament> {
    pub fn running(&self) -> Result<Running<'_>, Refusal> {
        if self.state == TournamentState::InProgress {
            Ok(Running(self))
        } else {
            Err(ConflictCode::TournamentLocked.because("Le tournoi n'est pas en cours."))
        }
    }

    pub fn not_started(&self) -> Result<NotStarted<'_>, Refusal> {
        if self.state.has_started() { Err(ConflictCode::TournamentLocked.into()) } else { Ok(NotStarted(self)) }
    }
}

struct Row {
    id: TournamentId,
    game_id: GameId,
    participation: Participation,
    ruleset: Value,
    capacity: Option<i32>,
    registration_mode: RegistrationMode,
    state: TournamentState,
    opens_at: Option<Timestamp>,
    closes_at: Option<Timestamp>,
    version: i32,
    role: Option<StaffRole>,
}

macro_rules! select {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            Row,
            r#"SELECT t.id AS "id!: _", t.game_id AS "game_id!: _", t.participation AS "participation!: _", t.ruleset AS "ruleset!", t.capacity,
                      t.registration_mode AS "registration_mode!: _", t.state AS "state!: _", t.check_in_opens_at AS "opens_at: _",
                      t.check_in_closes_at AS "closes_at: _", t.version AS "version!", s.role AS "role?: _"
               FROM tournaments t LEFT JOIN tournament_staff s ON s.tournament_id = t.id AND s.account_id = $2
               WHERE t.id = $1"# + $tail,
            $($arg),*
        )
    };
}

/// Un brouillon n'existe que pour son équipe.
fn visible(row: Option<Row>, me: Option<&Identity>) -> Result<Tournament> {
    let row = found(row)?;
    let role = if me.is_some_and(|me| me.is(GlobalRole::TournamentAdmin)) { Some(StaffRole::Owner) } else { row.role };
    if row.state == TournamentState::Draft && role.is_none() {
        return Err(Refusal::NotFound.into());
    }
    Ok(Tournament {
        id: row.id,
        game_id: row.game_id,
        participation: row.participation,
        ruleset: Ruleset::deserialize(&row.ruleset).map_err(Error::corrupt)?,
        capacity: row.capacity,
        registration_mode: row.registration_mode,
        state: row.state,
        check_in: row.opens_at.zip(row.closes_at).map(|(opens_at, closes_at)| CheckIn { opens_at, closes_at }),
        version: row.version,
        role,
        raw_ruleset: row.ruleset,
    })
}

/// Lit un tournoi, après avoir appliqué ses échéances.
pub async fn read(db: &mut PgConnection, me: Option<&Identity>, id: TournamentId) -> Result<Tournament> {
    let account = me.map(|me| me.account.0);
    let tournament = visible(select!("", id.0, account).fetch_optional(&mut *db).await?, me)?;
    if deadlines::are_due(&mut *db, id).await? {
        let mut tx = db.begin().await?;
        lock(&mut tx, me, id).await?;
        tx.commit().await?;
        return visible(select!("", id.0, account).fetch_optional(db).await?, me);
    }
    Ok(tournament)
}

/// Verrouille un tournoi jusqu'à la fin de la transaction, après avoir appliqué ses échéances.
pub async fn lock(db: &mut PgConnection, me: Option<&Identity>, id: TournamentId) -> Result<Locked<Tournament>> {
    // Deux requêtes : une seule lirait l'équipe d'organisation telle qu'avant l'attente du verrou.
    query!("SELECT id FROM tournaments WHERE id = $1 FOR UPDATE", id.0).fetch_optional(&mut *db).await?;
    let row = select!("", id.0, me.map(|me| me.account.0)).fetch_optional(&mut *db).await?;
    let tournament = Locked(visible(row, me)?);
    if deadlines::are_due(&mut *db, id).await? {
        deadlines::apply(db, &tournament).await?;
    }
    Ok(tournament)
}

// ── Représentations ─────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct Summary {
    pub id: TournamentId,
    pub slug: String,
    pub name: String,
    pub game: Game,
    pub participation: Participation,
    pub state: TournamentState,
    pub capacity: Option<i32>,
    pub entry_count: i64,
    pub starts_at: Option<Timestamp>,
    pub version: i32,
    #[serde(skip)]
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
pub struct Detail {
    #[serde(flatten)]
    pub summary: Summary,
    pub description: String,
    /// Tel qu'il a été reçu.
    pub ruleset: Value,
    pub registration_mode: RegistrationMode,
    pub check_in: Option<CheckIn>,
    pub cancel_reason: Option<String>,
    pub stages: Vec<StageView>,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
}

struct SummaryRow {
    id: TournamentId,
    slug: String,
    name: String,
    game_id: GameId,
    game_name: String,
    game_abbreviation: String,
    participation: Participation,
    state: TournamentState,
    capacity: Option<i32>,
    entry_count: i64,
    starts_at: Option<Timestamp>,
    version: i32,
    created_at: Timestamp,
}

impl From<SummaryRow> for Summary {
    fn from(row: SummaryRow) -> Self {
        let game = Game { id: row.game_id, name: row.game_name, abbreviation: row.game_abbreviation, sort: String::new() };
        let SummaryRow { id, slug, name, participation, state, capacity, entry_count, starts_at, version, created_at, .. } = row;
        Self { id, slug, name, game, participation, state, capacity, entry_count, starts_at, version, created_at }
    }
}

macro_rules! summaries {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            SummaryRow,
            r#"SELECT t.id AS "id: _", t.slug, t.name, t.game_id AS "game_id: _", g.name AS game_name, g.abbreviation AS game_abbreviation,
                      t.participation AS "participation: _", t.state AS "state: _", t.capacity, t.starts_at AS "starts_at: _", t.version,
                      t.created_at AS "created_at: _",
                      (SELECT count(*) FROM entries e WHERE e.tournament_id = t.id
                       AND e.state IN ('accepted', 'checked_in', 'active', 'eliminated', 'finished')) AS "entry_count!"
               FROM tournaments t JOIN games g ON g.id = t.game_id "# + $tail,
            $($arg),*
        )
    };
}

#[derive(Debug, Default)]
pub struct Filter<'a> {
    pub search: Option<&'a str>,
    pub state: Option<TournamentState>,
    pub game: Option<GameId>,
}

/// Tournois visibles, du plus récent au plus ancien.
pub async fn list(db: &mut PgConnection, me: Option<&Identity>, filter: Filter<'_>, paging: &Paging) -> Result<Page<Summary>> {
    let (created_at, id) = paging.after::<(i64, TournamentId)>()?.unzip();
    let rows = summaries!(
        "WHERE (t.state <> 'draft' OR $1 OR EXISTS (
                SELECT 1 FROM tournament_staff s WHERE s.tournament_id = t.id AND s.account_id = $2))
           AND ($3::text IS NULL OR t.name ILIKE $3)
           AND ($4::text IS NULL OR t.state = $4)
           AND ($5::uuid IS NULL OR t.game_id = $5)
           AND ($6::timestamptz IS NULL OR (t.created_at, t.id) < ($6, $7::uuid))
         ORDER BY t.created_at DESC, t.id DESC LIMIT $8",
        me.is_some_and(|me| me.is(GlobalRole::TournamentAdmin)),
        me.map(|me| me.account.0),
        pattern(filter.search),
        filter.state.map(TournamentState::as_str),
        filter.game.map(|id| id.0),
        created_at.and_then(Timestamp::from_micros).map(|date| date.0),
        id.map(|id| id.0),
        paging.rows()
    );
    let summaries = rows.fetch_all(db).await?.into_iter().map(Summary::from).collect();
    paging.page(summaries, |row: &Summary| (row.created_at.micros(), row.id))
}

pub async fn detail(db: &mut PgConnection, id: TournamentId) -> Result<Detail> {
    let summary: Summary = found(summaries!("WHERE t.id = $1", id.0).fetch_optional(&mut *db).await?)?.into();
    let row = query!(
        r#"SELECT description, ruleset, registration_mode AS "registration_mode: RegistrationMode", cancel_reason,
                  check_in_opens_at AS "opens_at: Timestamp", check_in_closes_at AS "closes_at: Timestamp",
                  started_at AS "started_at: Timestamp", completed_at AS "completed_at: Timestamp"
           FROM tournaments WHERE id = $1"#,
        id.0
    )
    .fetch_one(&mut *db)
    .await?;
    let ruleset = Ruleset::deserialize(&row.ruleset).map_err(Error::corrupt)?;
    let stages = stages::of_tournament(db, id).await?;
    Ok(Detail {
        summary,
        description: row.description,
        ruleset: row.ruleset,
        registration_mode: row.registration_mode,
        check_in: row.opens_at.zip(row.closes_at).map(|(opens_at, closes_at)| CheckIn { opens_at, closes_at }),
        cancel_reason: row.cancel_reason,
        stages: stages.into_iter().map(|stage| stage.view(&ruleset)).collect::<Result<_>>()?,
        started_at: row.started_at,
        completed_at: row.completed_at,
    })
}

// ── Écriture ────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct NewTournament {
    pub name: String,
    pub slug: Option<String>,
    #[serde(default)]
    pub description: String,
    pub game_id: GameId,
    /// Complète les trois champs suivants quand ils sont absents.
    pub preset_id: Option<PresetId>,
    pub participation: Option<Participation>,
    pub ruleset: Option<Value>,
    pub stages: Option<Vec<Value>>,
    pub capacity: Option<i32>,
    pub registration_mode: Option<RegistrationMode>,
    pub check_in: Option<CheckIn>,
    pub starts_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize)]
pub struct Change {
    pub name: Option<String>,
    pub slug: Option<String>,
    pub description: Option<String>,
    pub game_id: Option<GameId>,
    pub participation: Option<Participation>,
    pub ruleset: Option<Value>,
    #[serde(default, deserialize_with = "nullable")]
    pub capacity: Option<Option<i32>>,
    pub registration_mode: Option<RegistrationMode>,
    #[serde(default, deserialize_with = "nullable")]
    pub check_in: Option<Option<CheckIn>>,
    #[serde(default, deserialize_with = "nullable")]
    pub starts_at: Option<Option<Timestamp>>,
}

impl CheckIn {
    fn check(self) -> Result<(), Refusal> {
        if self.opens_at < self.closes_at {
            Ok(())
        } else {
            Err(Refusal::field("/check_in/closes_at", "La fin doit suivre l'ouverture."))
        }
    }
}

/// Crée un brouillon, dont l'auteur devient propriétaire.
pub async fn create(db: &mut PgConnection, owner: AccountId, new: NewTournament) -> Result<TournamentId> {
    let preset = match new.preset_id {
        Some(id) => {
            let preset =
                presets::find(&mut *db, id).await?.filter(|preset| preset.game_id.is_none_or(|game| game == new.game_id));
            Some(preset.ok_or_else(|| Refusal::field("/preset_id", "Préréglage inconnu pour ce jeu."))?)
        }
        None => None,
    };
    let preset = preset.map(|preset| (preset.participation, preset.ruleset, preset.stages.0));
    let (participation, ruleset, stages) = match (preset, new.participation, new.ruleset, new.stages) {
        (Some((participation, ruleset, stages)), chosen, chosen_ruleset, chosen_stages) => {
            (chosen.unwrap_or(participation), chosen_ruleset.unwrap_or(ruleset), chosen_stages.unwrap_or(stages))
        }
        (None, Some(participation), Some(ruleset), Some(stages)) => (participation, ruleset, stages),
        _ => return Err(Refusal::field("", "Aucune des formes prévues ne correspond.").into()),
    };
    games::require(&mut *db, new.game_id).await?;
    let stages = presets::specs(&stages)?;
    presets::check(&mut *db, Some(new.game_id), participation, &ruleset, &stages).await?;
    if let Some(check_in) = new.check_in {
        check_in.check()?;
    }
    let slug = match new.slug {
        Some(slug) => slug,
        None => free_slug(&mut *db, &new.name).await?,
    };
    let id: TournamentId = fresh();
    query!(
        "INSERT INTO tournaments (id, slug, name, description, game_id, participation, ruleset, capacity, registration_mode,
                                  check_in_opens_at, check_in_closes_at, starts_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        id.0,
        slug,
        new.name,
        new.description,
        new.game_id.0,
        participation.as_str(),
        ruleset,
        new.capacity,
        new.registration_mode.unwrap_or(RegistrationMode::Open).as_str(),
        new.check_in.map(|check_in| check_in.opens_at.0),
        new.check_in.map(|check_in| check_in.closes_at.0),
        new.starts_at.map(|date| date.0)
    )
    .execute(&mut *db)
    .await?;
    query!("INSERT INTO tournament_staff (tournament_id, account_id, role) VALUES ($1, $2, 'owner')", id.0, owner.0)
        .execute(&mut *db)
        .await?;
    for (position, stage) in (1..).zip(&stages) {
        stages::insert(&mut *db, id, position, stage).await?;
    }
    Ok(id)
}

async fn free_slug(db: &mut PgConnection, name: &str) -> Result<String> {
    let base = slug(name);
    let taken =
        query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM tournaments WHERE slug = $1) AS "taken!""#, base).fetch_one(db).await?;
    Ok(if taken { format!("{base}-{:08x}", rand::random::<u32>()) } else { base })
}

/// Modifie un tournoi. Le jeu, la participation et le ruleset se figent au démarrage, et la
/// participation dès la première inscription.
pub async fn update(db: &mut PgConnection, tournament: &Locked<Tournament>, change: Change) -> Result<()> {
    let id = tournament.id;
    let ruleset = check_rules(&mut *db, tournament, &change).await?;
    if let Some(Some(capacity)) = change.capacity
        && i64::from(capacity) < accepted(&mut *db, id).await?
    {
        return Err(Refusal::field("/capacity", "Capacité inférieure au nombre de participants acceptés.").into());
    }
    if let Some(Some(check_in)) = change.check_in {
        check_in.check()?;
    }
    let check_in = change.check_in.unwrap_or(tournament.check_in);
    query!(
        "UPDATE tournaments SET name = COALESCE($2, name), slug = COALESCE($3, slug), description = COALESCE($4, description),
                game_id = COALESCE($5, game_id), participation = COALESCE($6, participation), ruleset = $7, capacity = $8,
                registration_mode = COALESCE($9, registration_mode), check_in_opens_at = $10, check_in_closes_at = $11,
                starts_at = CASE WHEN $12 THEN $13 ELSE starts_at END, version = version + 1, updated_at = now()
         WHERE id = $1",
        id.0,
        change.name,
        change.slug,
        change.description,
        change.game_id.map(|id| id.0),
        change.participation.map(Participation::as_str),
        ruleset,
        change.capacity.unwrap_or(tournament.capacity),
        change.registration_mode.map(RegistrationMode::as_str),
        check_in.map(|check_in| check_in.opens_at.0),
        check_in.map(|check_in| check_in.closes_at.0),
        change.starts_at.is_some(),
        change.starts_at.flatten().map(|date| date.0)
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Ruleset après la modification, si elle est permise.
async fn check_rules(db: &mut PgConnection, tournament: &Locked<Tournament>, change: &Change) -> Result<Value> {
    let merged = tournament.merged_ruleset(change);
    if change.game_id.is_none() && change.participation.is_none() && change.ruleset.is_none() {
        return Ok(merged);
    }
    if tournament.state.has_started() {
        return Err(ConflictCode::TournamentLocked.into());
    }
    let participation = change.participation.unwrap_or(tournament.participation);
    if participation != tournament.participation && has_entries(&mut *db, tournament.id).await? {
        return Err(ConflictCode::TournamentLocked.because("Des participants sont déjà inscrits.").into());
    }
    let game = change.game_id.unwrap_or(tournament.game_id);
    games::require(&mut *db, game).await?;
    let specs = stages::of_tournament(&mut *db, tournament.id).await?.into_iter().map(stages::Stage::into_spec);
    presets::check(db, Some(game), participation, &merged, &specs.collect::<Vec<_>>()).await?;
    Ok(merged)
}

async fn has_entries(db: &mut PgConnection, id: TournamentId) -> Result<bool> {
    let known = query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM entries WHERE tournament_id = $1) AS "known!""#, id.0);
    Ok(known.fetch_one(db).await?)
}

/// Participants qui occupent une place dans la capacité.
pub(crate) async fn accepted(db: &mut PgConnection, id: TournamentId) -> Result<i64> {
    let total = query_scalar!(
        r#"SELECT count(*) AS "total!" FROM entries
           WHERE tournament_id = $1 AND state IN ('accepted', 'checked_in', 'active', 'eliminated', 'finished')"#,
        id.0
    );
    Ok(total.fetch_one(db).await?)
}

pub async fn delete(db: &mut PgConnection, tournament: &Locked<Tournament>) -> Result<()> {
    if tournament.state != TournamentState::Draft {
        return Err(ConflictCode::TournamentLocked.because("Seul un brouillon se supprime.").into());
    }
    query!("DELETE FROM tournaments WHERE id = $1", tournament.id.0).execute(db).await?;
    Ok(())
}

/// Passe à un autre état (`domain.md`, § 5.1).
pub async fn transition(
    db: &mut PgConnection,
    mut tournament: Locked<Tournament>,
    to: TournamentState,
    reason: Option<&str>,
) -> Result<()> {
    if !tournament.state.allows(to) {
        return Err(ConflictCode::InvalidTransition.into());
    }
    if to == TournamentState::Cancelled && reason.is_none() {
        return Err(Refusal::field("/reason", "Motif obligatoire.").into());
    }
    let id = tournament.id;
    let first = match to {
        TournamentState::RegistrationOpen => Some(check_sequence(&mut *db, &tournament).await?),
        TournamentState::InProgress => {
            let first = check_sequence(&mut *db, &tournament).await?;
            crate::entries::settle(&mut *db, tournament.not_started()?).await?;
            Some(first)
        }
        TournamentState::Completed => {
            crate::competition::complete(&mut *db, tournament.running()?).await?;
            None
        }
        TournamentState::Cancelled => {
            crate::competition::abandon(&mut *db, id).await?;
            None
        }
        TournamentState::Draft | TournamentState::RegistrationClosed => None,
    };
    query!(
        "UPDATE tournaments SET state = $2, cancel_reason = CASE WHEN $2 = 'cancelled' THEN $3 END,
                started_at = CASE WHEN $2 = 'in_progress' THEN now() ELSE started_at END,
                completed_at = CASE WHEN $2 = 'completed' THEN now() ELSE completed_at END, version = version + 1, updated_at = now()
         WHERE id = $1",
        id.0,
        to.as_str(),
        reason
    )
    .execute(&mut *db)
    .await?;
    tournament.0.state = to;
    if let (TournamentState::InProgress, Some(first)) = (to, first) {
        crate::competition::open_first(db, tournament.running()?, first).await?;
    }
    Ok(())
}

/// Contrôle toute la suite d'étapes et rend la première.
async fn check_sequence(db: &mut PgConnection, tournament: &Tournament) -> Result<StageId> {
    let stages = stages::of_tournament(db, tournament.id).await?;
    let Some(first) = stages.first().map(|stage| stage.id) else {
        return Err(ConflictCode::InvalidTransition.because("Le tournoi n'a aucune étape.").into());
    };
    let specs: Vec<_> = stages.into_iter().map(stages::Stage::into_spec).collect();
    check_stages(specs.iter(), &tournament.ruleset)?;
    Ok(first)
}

// ── Équipe d'organisation ───────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct Staff {
    pub account_id: AccountId,
    pub player: Option<PlayerRef>,
    pub role: StaffRole,
}

struct StaffRow {
    account_id: AccountId,
    player_id: Option<domain::PlayerId>,
    handle: Option<String>,
    role: StaffRole,
}

impl From<StaffRow> for Staff {
    fn from(row: StaffRow) -> Self {
        let player = row.player_id.zip(row.handle).map(|(id, handle)| PlayerRef { id, handle });
        Self { account_id: row.account_id, player, role: row.role }
    }
}

macro_rules! select_staff {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            StaffRow,
            r#"SELECT s.account_id AS "account_id!: _", p.id AS "player_id?: _", p.handle AS "handle?", s.role AS "role!: _"
               FROM tournament_staff s LEFT JOIN players p ON p.account_id = s.account_id "# + $tail,
            $($arg),*
        )
    };
}

pub async fn staff(db: &mut PgConnection, id: TournamentId) -> Result<Vec<Staff>> {
    let rows = select_staff!(
        "WHERE s.tournament_id = $1 ORDER BY array_position(ARRAY['owner', 'organizer', 'referee'], s.role), s.account_id",
        id.0
    );
    Ok(rows.fetch_all(db).await?.into_iter().map(Staff::from).collect())
}

async fn staff_member(db: &mut PgConnection, tournament: TournamentId, account: AccountId) -> Result<Option<Staff>> {
    let row = select_staff!("WHERE s.tournament_id = $1 AND s.account_id = $2", tournament.0, account.0);
    Ok(row.fetch_optional(db).await?.map(Staff::from))
}

/// Donne un rôle. Un nouveau propriétaire remplace l'ancien, qui devient organisateur.
pub async fn set_staff(
    db: &mut PgConnection,
    tournament: &Locked<Tournament>,
    account: AccountId,
    role: StaffRole,
) -> Result<Staff> {
    let active = query_scalar!("SELECT id FROM accounts WHERE id = $1 AND status = 'active'", account.0);
    found(active.fetch_optional(&mut *db).await?)?;
    let current = staff_member(&mut *db, tournament.id, account).await?;
    if current.is_some_and(|current| current.role == StaffRole::Owner) && role != StaffRole::Owner {
        return Err(ConflictCode::OwnerCannotLeave.into());
    }
    if role == StaffRole::Owner {
        query!("UPDATE tournament_staff SET role = 'organizer' WHERE tournament_id = $1 AND role = 'owner'", tournament.id.0)
            .execute(&mut *db)
            .await?;
    }
    query!(
        "INSERT INTO tournament_staff (tournament_id, account_id, role) VALUES ($1, $2, $3)
         ON CONFLICT (tournament_id, account_id) DO UPDATE SET role = excluded.role",
        tournament.id.0,
        account.0,
        role.as_str()
    )
    .execute(&mut *db)
    .await?;
    found(staff_member(db, tournament.id, account).await?)
}

pub async fn remove_staff(db: &mut PgConnection, tournament: &Locked<Tournament>, account: AccountId) -> Result<()> {
    if found(staff_member(&mut *db, tournament.id, account).await?)?.role == StaffRole::Owner {
        return Err(ConflictCode::OwnerCannotLeave.into());
    }
    query!("DELETE FROM tournament_staff WHERE tournament_id = $1 AND account_id = $2", tournament.id.0, account.0)
        .execute(db)
        .await?;
    Ok(())
}
