//! Déroulement d'un tournoi : étapes, rencontres, retraits (`domain.md`, § 5 et 6).

use std::collections::{HashMap, HashSet};

use bracket::{EngineError, EntryStatus, MatchResult, Stage as Engine, StageType};
use domain::{
    AccountId, Confirmation, ConflictCode, EntryId, Game, MatchId, MatchState, OptionId, Refusal, Ruleset, StageId, StageState,
    Timestamp, TournamentId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::types::Json;
use sqlx::{PgConnection, query, query_scalar};

use crate::board::{self, Board};
use crate::error::{Error, Result};
use crate::matches::{self, Match};
use crate::stages::{self, Stage};
use crate::tournaments::Running;
use crate::{entries, fresh, games, ladder, standings};

/// Plus grande somme qu'une place peut atteindre dans une rencontre.
const MAXIMUM: i64 = 2_147_483_647;

// ── Étapes ──────────────────────────────────────────────────────────────────

/// Au démarrage : inscrit les participants dans la première étape et crée ses rencontres.
pub(crate) async fn open_first(db: &mut PgConnection, tournament: Running<'_>, first: StageId) -> Result<()> {
    let stage = stages::get(&mut *db, first).await?;
    let entries = entries::by_seed(&mut *db, tournament.id).await?;
    stages::write_entries(&mut *db, &stage, entries).await?;
    generate(db, tournament, &stage).await
}

/// Change l'état d'une étape à la demande d'un organisateur (`domain.md`, § 5.3).
pub async fn transition(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage, to: StageState) -> Result<()> {
    if !stage.state.allows(to) {
        return Err(ConflictCode::InvalidTransition.into());
    }
    match to {
        StageState::Ready => generate(db, tournament, stage).await,
        StageState::Pending => cancel_generation(db, stage).await,
        StageState::Completed => close(db, tournament, stage).await,
        StageState::Running => reopen(db, tournament, stage).await,
    }
}

/// Crée les rencontres d'une étape `pending` dont les participants sont connus.
async fn generate(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage) -> Result<()> {
    if stages::neighbour(&mut *db, stage, -1).await?.is_some_and(|previous| previous.state != StageState::Completed) {
        return Err(ConflictCode::StageNotComplete.because("L'étape précédente n'est pas terminée.").into());
    }
    let entries = stages::active_entries(&mut *db, stage.id).await?;
    stages::clear_entries(&mut *db, stage.id).await?;
    let count = entries.len();
    stages::write_entries(&mut *db, stage, entries).await?;
    if stage.is_ladder() {
        ladder::open(&mut *db, stage).await?;
    } else {
        check_tiers(stage, &tournament.ruleset, count)?;
        let mut board = Board::load(&mut *db, stage, &tournament.ruleset).await?;
        board.engine.generate()?;
        board.save(&mut *db, tournament, None).await?;
    }
    stages::set_state(db, stage.id, StageState::Ready).await
}

/// Refuse d'emblée un arbre dont la règle de qualification couperait un palier : l'étape ne pourrait pas se clore.
fn check_tiers(stage: &Stage, ruleset: &Ruleset, count: usize) -> Result<()> {
    let is_tree = matches!(stage.stage_type, StageType::SingleElimination | StageType::DoubleElimination);
    if !is_tree || stage.qualification.is_none() {
        return Ok(());
    }
    let mut trial = Engine::new(&stage.config()?, count, ruleset.rules())?;
    trial.generate()?;
    let keys: Vec<_> = trial.encounters().iter().map(|encounter| encounter.key).collect();
    for key in keys {
        if trial.encounter(key).is_some_and(|encounter| !encounter.state.is_over()) {
            trial.record(key, MatchResult::Forfeit(vec![2]))?;
        }
    }
    trial.qualifiers(&stage.rule()?)?;
    Ok(())
}

/// Annule la génération, si aucune rencontre n'a commencé.
async fn cancel_generation(db: &mut PgConnection, stage: &Stage) -> Result<()> {
    let known = matches::of_stage(&mut *db, stage.id).await?;
    if matches::any_started(&mut *db, &known).await? {
        return Err(ConflictCode::InvalidTransition.because("Une rencontre a déjà commencé.").into());
    }
    query!("DELETE FROM challenges WHERE stage_id = $1", stage.id.0).execute(&mut *db).await?;
    query!("DELETE FROM ladder_ratings WHERE stage_id = $1", stage.id.0).execute(&mut *db).await?;
    board::clear(&mut *db, stage.id).await?;
    stages::recall_excluded(&mut *db, stage.id).await?;
    // Un participant retiré entre-temps ne revient pas dans la nouvelle génération.
    let entries = stages::active_entries(&mut *db, stage.id).await?;
    write_remaining(&mut *db, stage, entries).await?;
    stages::set_state(db, stage.id, StageState::Pending).await
}

/// Inscrit ces participants dans une étape, sauf ceux qui ont quitté le tournoi.
async fn write_remaining(db: &mut PgConnection, stage: &Stage, mut entries: Vec<EntryId>) -> Result<()> {
    let gone = query_scalar!(
        r#"SELECT id AS "id: EntryId" FROM entries WHERE tournament_id = $1 AND state IN ('withdrawn', 'disqualified')"#,
        stage.tournament_id.0
    );
    let gone: HashSet<EntryId> = gone.fetch_all(&mut *db).await?.into_iter().collect();
    entries.retain(|entry| !gone.contains(entry));
    stages::write_entries(db, stage, entries).await
}

/// Clôt l'étape, fige son classement et transmet ses qualifiés.
async fn close(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage) -> Result<()> {
    let ruleset = &tournament.ruleset;
    let next = stages::neighbour(&mut *db, stage, 1).await?;
    let qualified = if stage.is_ladder() {
        let underway = query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM matches WHERE stage_id = $1 AND state IN ('live', 'reported', 'disputed')) AS "underway!""#,
            stage.id.0
        );
        if underway.fetch_one(&mut *db).await? {
            return Err(ConflictCode::StageNotComplete.because("Des rencontres sont en cours.").into());
        }
        cancel_challenges(&mut *db, stage.id, None).await?;
        if next.is_some() { ladder::qualifiers(&mut *db, stage, ruleset).await? } else { Vec::new() }
    } else {
        let board = Board::load(&mut *db, stage, ruleset).await?;
        if !board.engine.is_complete() {
            return Err(EngineError::StageNotComplete.into());
        }
        let seeds = if next.is_some() { board.engine.qualifiers(&stage.rule()?)? } else { Vec::new() };
        seeds.into_iter().map(|seed| board.entry(seed)).collect::<Result<_>>()?
    };
    standings::store(&mut *db, stage, ruleset).await?;
    stages::set_state(&mut *db, stage.id, StageState::Completed).await?;
    let Some(next) = next else { return Ok(()) };
    write_remaining(&mut *db, &next, qualified).await?;
    query!(
        "UPDATE stage_entries s SET status = CASE WHEN EXISTS (SELECT 1 FROM stage_entries n WHERE n.stage_id = $2 AND n.entry_id = s.entry_id)
             THEN 'advanced' ELSE 'eliminated' END
         WHERE s.stage_id = $1 AND s.status <> 'withdrawn'",
        stage.id.0,
        next.id.0
    )
    .execute(&mut *db)
    .await?;
    query!(
        "UPDATE entries e SET state = 'eliminated', updated_at = now() FROM stage_entries s
         WHERE s.stage_id = $1 AND s.entry_id = e.id AND s.status = 'eliminated' AND e.state = 'active'",
        stage.id.0
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Rouvre une étape close, si la suivante n'a pas commencé.
async fn reopen(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage) -> Result<()> {
    if let Some(next) = stages::neighbour(&mut *db, stage, 1).await? {
        match next.state {
            StageState::Pending => {}
            StageState::Ready => cancel_generation(&mut *db, &next).await?,
            StageState::Running | StageState::Completed => return Err(ConflictCode::DownstreamStarted.into()),
        }
        stages::clear_entries(&mut *db, next.id).await?;
        query!(
            "UPDATE entries e SET state = 'active', updated_at = now() FROM stage_entries s
             WHERE s.stage_id = $1 AND s.entry_id = e.id AND s.status = 'eliminated' AND e.state = 'eliminated'",
            stage.id.0
        )
        .execute(&mut *db)
        .await?;
        query!("UPDATE stage_entries SET status = 'active' WHERE stage_id = $1 AND status <> 'withdrawn'", stage.id.0)
            .execute(&mut *db)
            .await?;
    }
    // Retiré depuis la clôture : ses rencontres jouées restent acquises, mais il ne se qualifie plus.
    query!(
        "UPDATE stage_entries s SET status = 'withdrawn' FROM entries e
         WHERE s.stage_id = $1 AND e.id = s.entry_id AND e.state IN ('withdrawn', 'disqualified')",
        stage.id.0
    )
    .execute(&mut *db)
    .await?;
    standings::drop(&mut *db, stage.id).await?;
    stages::set_state(&mut *db, stage.id, StageState::Running).await?;
    if stage.is_ladder() {
        forfeit_withdrawn(&mut *db, tournament, stage).await?;
        ladder::replay(db, stage, &tournament.ruleset).await
    } else {
        Board::load(&mut *db, stage, &tournament.ruleset).await?.save(db, tournament, None).await
    }
}

/// Crée le tour suivant d'un suisse ou d'une étape FFA, et rend son numéro.
pub async fn next_round(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage) -> Result<i32> {
    require_rounds(stage)?;
    let mut board = Board::load(&mut *db, stage, &tournament.ruleset).await?;
    board.engine.generate()?;
    let round = i32::try_from(board.engine.round()).map_err(Error::corrupt)?;
    board.save(&mut *db, tournament, None).await?;
    stages::touch(db, stage.id).await?;
    Ok(round)
}

/// Annule le dernier tour, si aucune de ses rencontres n'a commencé.
pub async fn cancel_round(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage, round: i32) -> Result<()> {
    require_rounds(stage)?;
    let mut known = matches::of_stage(&mut *db, stage.id).await?;
    let last = known.iter().map(|m| m.round).max().unwrap_or(0);
    if round > last {
        return Err(Refusal::NotFound.into());
    }
    if round < last {
        return Err(ConflictCode::InvalidTransition.because("Seul le dernier tour s'annule.").into());
    }
    if round == 1 {
        return Err(ConflictCode::InvalidTransition.because("Le premier tour s'annule avec la génération de l'étape.").into());
    }
    known.retain(|m| m.round == round);
    if matches::any_started(&mut *db, &known).await? {
        return Err(ConflictCode::InvalidTransition.because("Une rencontre de ce tour a commencé.").into());
    }
    board::drop_round(&mut *db, stage.id, round).await?;
    // Recalcule les statuts, qui dépendent du dernier tour.
    Board::load(&mut *db, stage, &tournament.ruleset).await?.save(&mut *db, tournament, None).await?;
    stages::touch(db, stage.id).await
}

fn require_rounds(stage: &Stage) -> Result<()> {
    if !matches!(stage.stage_type, StageType::Swiss | StageType::FfaPoints) {
        return Err(ConflictCode::InvalidTransition.because("Seuls un suisse et une étape FFA avancent par tours.").into());
    }
    stage.require_open()
}

// ── Rencontres ──────────────────────────────────────────────────────────────

pub async fn start(db: &mut PgConnection, _tournament: Running<'_>, m: &Match) -> Result<()> {
    m.require_open_stage()?;
    match m.state {
        MatchState::Ready => {}
        MatchState::Pending => return Err(ConflictCode::MatchNotReady.into()),
        _ => return Err(ConflictCode::InvalidTransition.into()),
    }
    query!(
        "UPDATE matches SET state = 'live', started_at = now(), version = version + 1, updated_at = now() WHERE id = $1",
        m.id.0
    )
    .execute(&mut *db)
    .await?;
    stages::mark_running(db, m.stage_id).await
}

/// Score déclaré par un camp.
#[derive(Debug, Deserialize)]
pub struct ReportInput {
    pub games: Vec<Game>,
    pub evidence_url: Option<String>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub slot: i32,
    pub games: Json<Vec<Game>>,
    pub evidence_url: Option<String>,
    pub note: String,
    pub created_at: Timestamp,
}

pub async fn reports(db: &mut PgConnection, id: MatchId) -> Result<Vec<Report>> {
    let rows = sqlx::query_as!(
        Report,
        r#"SELECT slot, games AS "games: _", evidence_url, note, created_at AS "created_at: _" FROM score_reports WHERE match_id = $1 ORDER BY slot"#,
        id.0
    );
    Ok(rows.fetch_all(db).await?)
}

/// Résultat des manches saisies.
pub(crate) fn played(games: &[Game]) -> MatchResult {
    MatchResult::Played(games.iter().map(|game| game.values.clone()).collect())
}

/// Le même score déclaré par l'autre camp termine la rencontre ; un autre ouvre un litige.
pub async fn report(
    db: &mut PgConnection,
    tournament: Running<'_>,
    m: &Match,
    slot: u32,
    author: AccountId,
    input: &ReportInput,
) -> Result<()> {
    require_reportable(m)?;
    if tournament.ruleset.evidence_required && input.evidence_url.is_none() {
        return Err(Refusal::field("/evidence_url", "Une capture est exigée.").into());
    }
    check_games(&mut *db, tournament, m, &input.games).await?;
    let result = played(&input.games);
    check(&mut *db, tournament, m, &result).await?;
    let slot = i32::try_from(slot).map_err(Error::corrupt)?;
    query!("DELETE FROM score_reports WHERE match_id = $1 AND slot = $2", m.id.0, slot).execute(&mut *db).await?;
    query!(
        "INSERT INTO score_reports (id, match_id, slot, account_id, games, evidence_url, note) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        fresh::<uuid::Uuid>(),
        m.id.0,
        slot,
        author.0,
        Json(&input.games) as _,
        input.evidence_url,
        input.note
    )
    .execute(&mut *db)
    .await?;
    let mut others = reports(&mut *db, m.id).await?;
    others.retain(|report| report.slot != slot);
    if others.iter().any(|report| played(&report.games) != result) {
        matches::set_state(db, m.id, MatchState::Disputed).await
    } else if !others.is_empty() && tournament.ruleset.confirmation == Confirmation::Opponent {
        record(db, tournament, m, &result, Some(&input.games), None).await
    } else {
        matches::set_state(db, m.id, MatchState::Reported).await
    }
}

/// Une rencontre reçoit des scores quand elle est lancée.
fn require_reportable(m: &Match) -> Result<()> {
    m.require_open_stage()?;
    match m.state {
        state if state.is_underway() => Ok(()),
        MatchState::Completed => Err(ConflictCode::InvalidTransition.into()),
        _ => Err(ConflictCode::MatchNotReady.into()),
    }
}

/// Contrôle les cartes, les choix et l'ordre de grandeur des valeurs.
async fn check_games(db: &mut PgConnection, tournament: Running<'_>, m: &Match, games: &[Game]) -> Result<()> {
    let maps: Vec<_> = games.iter().filter_map(|game| game.map_id).collect();
    let options: Vec<OptionId> = games.iter().flat_map(|game| game.option_ids.iter().flatten().copied()).collect();
    games::require(&mut *db, tournament.game_id).await?;
    let maps = games::known_maps(&mut *db, Some(tournament.game_id), &maps).await?;
    let options = games::known_options(db, tournament.game_id, tournament.ruleset.option_kind.kind(), &options).await?;
    let mut totals: HashMap<usize, i64> = HashMap::new();
    for (i, game) in games.iter().enumerate() {
        for (slot, value) in game.values.iter().enumerate() {
            *totals.entry(slot).or_default() += value.unwrap_or(0);
        }
        if game.map_id.is_some_and(|map| !maps.contains(&map)) {
            return Err(Refusal::field(format!("/games/{i}/map_id"), "Carte absente de ce jeu.").into());
        }
        if !game.option_ids.is_empty() && game.option_ids.len() != m.slots.len() {
            return Err(Refusal::field(format!("/games/{i}/option_ids"), "Un choix attendu par place.").into());
        }
        if let Some(slot) = game.option_ids.iter().position(|option| option.is_some_and(|option| !options.contains(&option))) {
            return Err(Refusal::field(format!("/games/{i}/option_ids/{slot}"), "Choix non prévu par ce tournoi.").into());
        }
    }
    if totals.into_values().any(|total| total > MAXIMUM) {
        return Err(EngineError::InvalidResult.into());
    }
    Ok(())
}

/// Vérifie un résultat sans l'enregistrer.
async fn check(db: &mut PgConnection, tournament: Running<'_>, m: &Match, result: &MatchResult) -> Result<()> {
    if m.is_ladder() {
        return ladder::score(m, &tournament.ruleset, result).map(|_| ());
    }
    let stage = stages::get(&mut *db, m.stage_id).await?;
    Board::load(db, &stage, &tournament.ruleset).await?.engine.record(m.key, result.clone())?;
    Ok(())
}

/// Enregistre ou corrige un résultat, et tout ce qui en découle.
///
/// Sans `games`, c'est un forfait : les manches déjà saisies restent consultables. `at` est la fin
/// de la rencontre, maintenant par défaut.
pub(crate) async fn record(
    db: &mut PgConnection,
    tournament: Running<'_>,
    m: &Match,
    result: &MatchResult,
    games: Option<&[Game]>,
    at: Option<Timestamp>,
) -> Result<()> {
    let stage = stages::get(&mut *db, m.stage_id).await?;
    stage.require_open()?;
    let corrects = m.state == MatchState::Completed;
    if stage.is_ladder() {
        ladder::record(&mut *db, tournament, m, result, at, false).await?;
    } else {
        let mut board = Board::load(&mut *db, &stage, &tournament.ruleset).await?;
        if corrects {
            board.require_idle(m.key)?;
        }
        board.engine.record(m.key, result.clone())?;
        board.save(&mut *db, tournament, at).await?;
    }
    if let Some(games) = games {
        matches::write_games(&mut *db, m.id, games).await?;
    }
    if corrects {
        // Une correction change la version même si l'issue reste la même.
        matches::touch(&mut *db, m.id).await?;
    }
    stages::mark_running(&mut *db, stage.id).await?;
    if stage.is_ladder() {
        ladder::replay(db, &stage, &tournament.ruleset).await?;
    }
    Ok(())
}

/// Résultat saisi par un arbitre : les manches jouées ou, sans elles, les places forfaites.
pub async fn set_result(
    db: &mut PgConnection,
    tournament: Running<'_>,
    m: &Match,
    games: Option<&[Game]>,
    mut forfeits: Vec<u32>,
) -> Result<()> {
    let result = if let Some(games) = games {
        check_games(&mut *db, tournament, m, games).await?;
        played(games)
    } else {
        forfeits.sort_unstable();
        MatchResult::Forfeit(forfeits)
    };
    record(db, tournament, m, &result, games, None).await
}

/// Ramène une rencontre à `ready` et efface ses scores.
pub async fn reset(db: &mut PgConnection, tournament: Running<'_>, m: &Match) -> Result<()> {
    let stage = stages::get(&mut *db, m.stage_id).await?;
    stage.require_open()?;
    let is_over = m.state == MatchState::Completed;
    if !is_over && !m.state.is_underway() {
        return Err(ConflictCode::InvalidTransition.into());
    }
    if is_over && m.result().is_none() {
        return Err(ConflictCode::InvalidTransition.because("Un bye ou un forfait dû à un retrait ne se rouvre pas.").into());
    }
    if stage.is_ladder() {
        ladder::reset(&mut *db, m.id, MatchState::Ready).await?;
        forfeit_withdrawn(&mut *db, tournament, &stage).await?;
        return ladder::replay(db, &stage, &tournament.ruleset).await;
    }
    if !is_over {
        return ladder::reset(db, m.id, MatchState::Ready).await;
    }
    let mut board = Board::load(&mut *db, &stage, &tournament.ruleset).await?;
    board.require_idle(m.key)?;
    board.engine.reopen(m.key)?;
    board.save(db, tournament, None).await
}

pub async fn cancel(db: &mut PgConnection, tournament: Running<'_>, m: &Match) -> Result<()> {
    let stage = stages::get(&mut *db, m.stage_id).await?;
    stage.require_open()?;
    if !stage.is_ladder() || m.state == MatchState::Cancelled {
        return Err(ConflictCode::InvalidTransition.because("Seule une rencontre de ladder s'annule.").into());
    }
    ladder::reset(&mut *db, m.id, MatchState::Cancelled).await?;
    ladder::replay(db, &stage, &tournament.ruleset).await
}

/// Garde la trace d'une correction (`domain.md`, § 5.5).
pub async fn log_correction(db: &mut PgConnection, before: &Match, author: AccountId, reason: &str) -> Result<()> {
    let content = |m: &Match| -> Result<Value> {
        let mut view = serde_json::to_value(m).map_err(Error::corrupt)?;
        let kept = ["state", "outcome", "slots", "games"].map(|name| (name.to_owned(), view[name].take()));
        Ok(Value::Object(Map::from_iter(kept)))
    };
    let after = matches::get(&mut *db, before.id).await?;
    query!(
        "INSERT INTO match_corrections (id, match_id, account_id, previous, current, reason) VALUES ($1, $2, $3, $4, $5, $6)",
        fresh::<uuid::Uuid>(),
        before.id.0,
        author.0,
        content(before)?,
        content(&after)?,
        reason
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Joue le tour suivant du choix des cartes.
pub async fn veto(db: &mut PgConnection, tournament: Running<'_>, m: &Match, slot: u32, map: domain::MapId) -> Result<()> {
    require_vetoable(m)?;
    let used: Vec<_> = m.vetoes.iter().map(|veto| veto.map_id).collect();
    let steps = domain::veto(&tournament.ruleset.veto, &tournament.ruleset.map_pool, &used, slot, map)?;
    for (number, step) in (used.len() + 1..).zip(steps) {
        query!(
            "INSERT INTO match_vetoes (match_id, step, slot, action, map_id) VALUES ($1, $2, $3, $4, $5)",
            m.id.0,
            i32::try_from(number).map_err(Error::corrupt)?,
            step.slot.map(i32::try_from).transpose().map_err(Error::corrupt)?,
            step.action.as_str(),
            step.map.0
        )
        .execute(&mut *db)
        .await?;
    }
    matches::touch(db, m.id).await
}

/// Le choix des cartes se fait avant la première manche.
fn require_vetoable(m: &Match) -> Result<()> {
    m.require_open_stage()?;
    if matches!(m.state, MatchState::Ready | MatchState::Live) { Ok(()) } else { Err(ConflictCode::MatchNotReady.into()) }
}

// ── Participants ────────────────────────────────────────────────────────────

/// Abandon ou disqualification en cours de tournoi : les rencontres restantes deviennent des forfaits.
pub(crate) async fn withdraw(db: &mut PgConnection, tournament: Running<'_>, entry: EntryId) -> Result<()> {
    for stage in stages::open_for(&mut *db, entry).await? {
        if stage.state == StageState::Pending {
            stages::set_status(&mut *db, stage.id, entry, EntryStatus::Withdrawn).await?;
        } else if stage.is_ladder() {
            stages::set_status(&mut *db, stage.id, entry, EntryStatus::Withdrawn).await?;
            cancel_challenges(&mut *db, stage.id, Some(entry)).await?;
            forfeit_withdrawn(&mut *db, tournament, &stage).await?;
            ladder::replay(&mut *db, &stage, &tournament.ruleset).await?;
        } else {
            let mut board = Board::load(&mut *db, &stage, &tournament.ruleset).await?;
            board.engine.withdraw(board.seed(entry).ok_or(Refusal::NotFound)?)?;
            board.save(&mut *db, tournament, None).await?;
        }
    }
    Ok(())
}

/// Annule une disqualification, tant que ses effets n'ont pas servi.
pub(crate) async fn reinstate(db: &mut PgConnection, tournament: Running<'_>, entry: EntryId) -> Result<()> {
    let stages = stages::open_for(&mut *db, entry).await?;
    if stages.is_empty() {
        if stages::excludes(&mut *db, entry).await? {
            let detail = "Cette étape a été générée sans ce participant : il faut d'abord annuler sa génération.";
            return Err(ConflictCode::StageLocked.because(detail).into());
        }
        return Err(ConflictCode::StageComplete.because("Aucune étape à venir ou en cours ne compte ce participant.").into());
    }
    for stage in stages {
        if stage.state == StageState::Pending {
            stages::set_status(&mut *db, stage.id, entry, EntryStatus::Active).await?;
        } else if stage.is_ladder() {
            stages::set_status(&mut *db, stage.id, entry, EntryStatus::Active).await?;
            for m in matches::of_stage(&mut *db, stage.id).await?.iter().filter(|m| m.has_auto_forfeit(entry)) {
                ladder::reset(&mut *db, m.id, MatchState::Ready).await?;
            }
            forfeit_withdrawn(&mut *db, tournament, &stage).await?;
            ladder::replay(&mut *db, &stage, &tournament.ruleset).await?;
        } else {
            let mut board = Board::load(&mut *db, &stage, &tournament.ruleset).await?;
            for (key, _) in board.matches.iter().filter(|(_, m)| m.has_auto_forfeit(entry)) {
                board.require_idle(*key)?;
            }
            board.engine.reinstate(board.seed(entry).ok_or(Refusal::NotFound)?)?;
            board.save(&mut *db, tournament, None).await?;
        }
    }
    Ok(())
}

/// Ladder : une rencontre ouverte d'un participant retiré est perdue par forfait.
async fn forfeit_withdrawn(db: &mut PgConnection, tournament: Running<'_>, stage: &Stage) -> Result<()> {
    let gone = query_scalar!(
        r#"SELECT entry_id AS "id: EntryId" FROM stage_entries WHERE stage_id = $1 AND status = 'withdrawn'"#,
        stage.id.0
    );
    let gone: HashSet<EntryId> = gone.fetch_all(&mut *db).await?.into_iter().collect();
    if gone.is_empty() {
        return Ok(());
    }
    for m in matches::of_stage(&mut *db, stage.id).await?.iter().filter(|m| m.state.is_open()) {
        let is_gone = |slot: &&matches::Slot| slot.entry.as_ref().is_some_and(|entry| gone.contains(&entry.id));
        let lost: Vec<u32> = m.slots.iter().filter(is_gone).map(|slot| slot.number.unsigned_abs()).collect();
        if !lost.is_empty() {
            ladder::record(&mut *db, tournament, m, &MatchResult::Forfeit(lost), None, true).await?;
        }
    }
    Ok(())
}

/// Annule les défis sans réponse d'un ladder, ou d'un seul de ses participants.
async fn cancel_challenges(db: &mut PgConnection, stage: StageId, entry: Option<EntryId>) -> Result<()> {
    query!(
        "UPDATE challenges SET state = 'cancelled', updated_at = now() WHERE stage_id = $1 AND state = 'proposed'
         AND ($2::uuid IS NULL OR $2 IN (challenger_entry_id, challenged_entry_id))",
        stage.0,
        entry.map(|id| id.0)
    )
    .execute(db)
    .await?;
    Ok(())
}

// ── Tournoi ─────────────────────────────────────────────────────────────────

/// Fige le classement final : les étapes les plus avancées d'abord, puis le rang dans l'étape.
pub(crate) async fn complete(db: &mut PgConnection, tournament: Running<'_>) -> Result<()> {
    let stages = stages::of_tournament(&mut *db, tournament.id).await?;
    if stages.iter().any(|stage| stage.state != StageState::Completed) {
        return Err(ConflictCode::StageNotComplete.into());
    }
    let disqualified = query_scalar!(
        r#"SELECT id AS "id: EntryId" FROM entries WHERE tournament_id = $1 AND state = 'disqualified'"#,
        tournament.id.0
    );
    let mut seen: HashSet<EntryId> = disqualified.fetch_all(&mut *db).await?.into_iter().collect();
    let (mut entries, mut ranks): (Vec<EntryId>, Vec<i32>) = (Vec::new(), Vec::new());
    for stage in stages.iter().rev() {
        let mut lines = standings::ranks(&mut *db, stage.id).await?;
        lines.retain(|(entry, _)| seen.insert(*entry));
        let before = entries.len();
        for (entry, rank) in &lines {
            // Deux poules ont chacune un troisième : ils partagent la même place finale.
            let better = lines.iter().filter(|(_, other)| other < rank).count();
            entries.push(*entry);
            ranks.push(i32::try_from(before + better + 1).map_err(Error::corrupt)?);
        }
    }
    query!(
        "UPDATE entries e SET final_rank = n.rank, updated_at = now() FROM unnest($1::uuid[], $2::int[]) AS n (id, rank) WHERE e.id = n.id",
        &entries as _,
        &ranks
    )
    .execute(&mut *db)
    .await?;
    query!(
        "UPDATE entries SET state = 'finished', updated_at = now() WHERE tournament_id = $1 AND state = 'active'",
        tournament.id.0
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Annule les rencontres et les défis encore ouverts.
pub(crate) async fn abandon(db: &mut PgConnection, tournament: TournamentId) -> Result<()> {
    query!(
        "UPDATE matches m SET state = 'cancelled', version = m.version + 1, updated_at = now() FROM stages s
         WHERE s.id = m.stage_id AND s.tournament_id = $1 AND m.state NOT IN ('completed', 'cancelled')",
        tournament.0
    )
    .execute(&mut *db)
    .await?;
    for stage in stages::of_tournament(&mut *db, tournament).await? {
        cancel_challenges(&mut *db, stage.id, None).await?;
    }
    Ok(())
}
