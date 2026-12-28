use std::collections::{HashMap, HashSet};

use domain::{
    ConflictCode, EntryId, EntryState, Identity, MatchId, Participation, PlayerId, Refusal, RegistrationMode, Roster, RosterRole,
    StaffRole, TeamId, TeamRole, Timestamp, TournamentId,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, query, query_as, query_scalar};
use time::OffsetDateTime;

use crate::error::{Result, found};
use crate::page::{Page, Paging};
use crate::players::PlayerRef;
use crate::stages::{self, EntryRef, SeedOrder, Seeded, Stage};
use crate::tournaments::{NotStarted, Tournament, accepted};
use crate::{Locked, competition, fresh, ladder, teams};

#[derive(Debug, Serialize)]
pub struct Entry {
    pub id: EntryId,
    pub tournament_id: TournamentId,
    pub kind: Participation,
    pub player_id: Option<PlayerId>,
    pub team_id: Option<TeamId>,
    pub display_name: String,
    pub state: EntryState,
    pub state_reason: Option<String>,
    pub seed: Option<i32>,
    pub final_rank: Option<i32>,
    pub members: Vec<EntryMember>,
    pub created_at: Timestamp,
}

#[derive(Debug, Serialize)]
pub struct EntryMember {
    pub player: PlayerRef,
    pub role: RosterRole,
}

/// `player_id` en solo, `team_id` en équipe, `display_name` en coop.
#[derive(Debug, Deserialize)]
pub struct NewEntry {
    pub player_id: Option<PlayerId>,
    pub team_id: Option<TeamId>,
    pub display_name: Option<String>,
    pub members: Option<Vec<MemberInput>>,
}

#[derive(Debug, Deserialize)]
pub struct MemberInput {
    pub player_id: PlayerId,
    pub role: RosterRole,
}

struct Row {
    id: EntryId,
    tournament_id: TournamentId,
    kind: Participation,
    player_id: Option<PlayerId>,
    team_id: Option<TeamId>,
    display_name: String,
    state: EntryState,
    state_reason: Option<String>,
    seed: Option<i32>,
    final_rank: Option<i32>,
    created_at: Timestamp,
}

macro_rules! select {
    ($tail:literal, $($arg:expr),*) => {
        query_as!(
            Row,
            r#"SELECT e.id AS "id: _", e.tournament_id AS "tournament_id: _", e.kind AS "kind: _", e.player_id AS "player_id: _",
                      e.team_id AS "team_id: _", e.display_name, e.state AS "state: _", e.state_reason, e.seed, e.final_rank,
                      e.created_at AS "created_at: _"
               FROM entries e "# + $tail,
            $($arg),*
        )
    };
}

/// Entoure une condition sur « ce joueur peut agir au nom du participant `e` » : le joueur en solo, le
/// propriétaire ou un capitaine actif de l'équipe, un membre du groupe en coop.
macro_rules! if_controlled {
    ($head:literal, $tail:literal, $player:expr $(, $arg:expr)*) => {
        query_scalar!(
            $head
                + r#" (e.player_id = $1
                       OR EXISTS (SELECT 1 FROM teams t WHERE t.id = e.team_id AND t.archived_at IS NULL AND (t.owner_player_id = $1
                                  OR EXISTS (SELECT 1 FROM team_members c WHERE c.team_id = t.id AND c.player_id = $1 AND c.role = 'captain' AND c.active)))
                       OR (e.kind = 'coop' AND EXISTS (SELECT 1 FROM entry_members m WHERE m.entry_id = e.id AND m.player_id = $1))) "#
                + $tail,
            $player
            $(, $arg)*
        )
    };
}

async fn with_members(db: &mut PgConnection, rows: Vec<Row>) -> Result<Vec<Entry>> {
    let ids: Vec<EntryId> = rows.iter().map(|row| row.id).collect();
    let mut members: HashMap<EntryId, Vec<EntryMember>> = HashMap::new();
    let found = query!(
        r#"SELECT m.entry_id AS "entry: EntryId", p.id AS "player: PlayerId", p.handle, m.role AS "role: RosterRole"
           FROM entry_members m JOIN players p ON p.id = m.player_id WHERE m.entry_id = ANY ($1) ORDER BY m.role, lower(p.handle)"#,
        &ids as _
    );
    for row in found.fetch_all(db).await? {
        let member = EntryMember { player: PlayerRef { id: row.player, handle: row.handle }, role: row.role };
        members.entry(row.entry).or_default().push(member);
    }
    let assemble = |row: Row| Entry {
        members: members.remove(&row.id).unwrap_or_default(),
        id: row.id,
        tournament_id: row.tournament_id,
        kind: row.kind,
        player_id: row.player_id,
        team_id: row.team_id,
        display_name: row.display_name,
        state: row.state,
        state_reason: row.state_reason,
        seed: row.seed,
        final_rank: row.final_rank,
        created_at: row.created_at,
    };
    Ok(rows.into_iter().map(assemble).collect())
}

pub async fn get(db: &mut PgConnection, id: EntryId) -> Result<Entry> {
    let row = found(select!("WHERE e.id = $1", id.0).fetch_optional(&mut *db).await?)?;
    found(with_members(db, vec![row]).await?.pop())
}

pub async fn tournament_of(db: &mut PgConnection, id: EntryId) -> Result<TournamentId> {
    found(query_scalar!("SELECT tournament_id FROM entries WHERE id = $1", id.0).fetch_optional(db).await?).map(TournamentId)
}

/// Inscriptions d'un tournoi, dans l'ordre d'arrivée.
pub async fn list(
    db: &mut PgConnection,
    tournament: TournamentId,
    state: Option<EntryState>,
    paging: &Paging,
) -> Result<Page<Entry>> {
    let (created_at, id) = paging.after::<(i64, EntryId)>()?.unzip();
    let rows = select!(
        "WHERE e.tournament_id = $1 AND ($2::text IS NULL OR e.state = $2)
           AND ($3::timestamptz IS NULL OR (e.created_at, e.id) > ($3, $4::uuid))
         ORDER BY e.created_at, e.id LIMIT $5",
        tournament.0,
        state.map(EntryState::as_str),
        created_at.and_then(Timestamp::from_micros).map(|date| date.0),
        id.map(|id| id.0),
        paging.rows()
    );
    let rows = rows.fetch_all(&mut *db).await?;
    paging.page(with_members(db, rows).await?, |entry| (entry.created_at.micros(), entry.id))
}

// ── Droits des joueurs ──────────────────────────────────────────────────────

/// Cette personne peut agir au nom du participant.
pub async fn is_controlled_by(db: &mut PgConnection, entry: EntryId, me: &Identity) -> Result<bool> {
    let Some(player) = me.player else { return Ok(false) };
    let row = if_controlled!(r#"SELECT 1 AS "one!" FROM entries e WHERE"#, "AND e.id = $2", player.0, entry.0);
    Ok(row.fetch_optional(db).await?.is_some())
}

/// Place que cette personne représente dans la rencontre.
pub async fn slot_of(db: &mut PgConnection, id: MatchId, me: Option<&Identity>) -> Result<Option<u32>> {
    let Some(player) = me.and_then(|me| me.player) else { return Ok(None) };
    let row = if_controlled!(
        "SELECT s.number FROM match_slots s JOIN entries e ON e.id = s.entry_id WHERE",
        "AND s.match_id = $2 ORDER BY s.number LIMIT 1",
        player.0,
        id.0
    );
    Ok(row.fetch_optional(db).await?.map(i32::unsigned_abs))
}

/// Participant actif de cette étape au nom duquel cette personne peut agir, autre que `except`.
pub(crate) async fn own_in_stage(
    db: &mut PgConnection,
    stage: domain::StageId,
    me: &Identity,
    except: EntryId,
) -> Result<Option<EntryId>> {
    let Some(player) = me.player else { return Ok(None) };
    let row = if_controlled!(
        "SELECT e.id FROM entries e JOIN stage_entries s ON s.entry_id = e.id WHERE",
        "AND s.stage_id = $2 AND s.status = 'active' AND e.id <> $3 ORDER BY e.created_at, e.id LIMIT 1",
        player.0,
        stage.0,
        except.0
    );
    Ok(row.fetch_optional(db).await?.map(EntryId))
}

// ── Inscription ─────────────────────────────────────────────────────────────

/// Joueur, équipe ou groupe à inscrire, avec son nom affiché.
enum Subject {
    Solo(PlayerId),
    Team(TeamId),
    Coop,
}

impl Subject {
    async fn read(db: &mut PgConnection, kind: Participation, input: &NewEntry) -> Result<(Self, String)> {
        let missing = || Refusal::field(kind.subject(), "Champ obligatoire pour ce tournoi.");
        match kind {
            Participation::Solo => {
                let id = input.player_id.ok_or_else(missing)?;
                let handle = query_scalar!("SELECT handle FROM players WHERE id = $1", id.0).fetch_optional(db).await?;
                Ok((Self::Solo(id), handle.ok_or_else(|| Refusal::field("/player_id", "Joueur inconnu."))?))
            }
            Participation::Team => {
                let id = input.team_id.ok_or_else(missing)?;
                let name = query_scalar!("SELECT name FROM teams WHERE id = $1 AND archived_at IS NULL", id.0)
                    .fetch_optional(db)
                    .await?;
                Ok((Self::Team(id), name.ok_or_else(|| Refusal::field("/team_id", "Équipe inconnue ou dissoute."))?))
            }
            Participation::Coop => Ok((Self::Coop, input.display_name.clone().ok_or_else(missing)?)),
        }
    }

    const fn player(&self) -> Option<PlayerId> {
        match self {
            Self::Solo(id) => Some(*id),
            Self::Team(_) | Self::Coop => None,
        }
    }

    const fn team(&self) -> Option<TeamId> {
        match self {
            Self::Team(id) => Some(*id),
            Self::Solo(_) | Self::Coop => None,
        }
    }

    async fn is_represented_by(&self, db: &mut PgConnection, me: &Identity, input: &NewEntry) -> Result<bool> {
        match self {
            Self::Solo(id) => Ok(me.player == Some(*id)),
            Self::Team(id) => teams::is_led_by(db, *id, me.player).await,
            Self::Coop => Ok(input.members.iter().flatten().any(|member| me.player == Some(member.player_id))),
        }
    }
}

/// Inscrit un participant. Un ladder en cours en accepte après le démarrage.
pub async fn register(
    db: &mut PgConnection,
    tournament: &Locked<Tournament>,
    me: &Identity,
    input: &NewEntry,
) -> Result<EntryId> {
    let kind = tournament.participation;
    let present = match kind {
        Participation::Solo => input.player_id.is_some(),
        Participation::Team => input.team_id.is_some(),
        Participation::Coop => input.display_name.is_some(),
    };
    if !present {
        return Err(Refusal::field(kind.subject(), "Champ obligatoire pour ce tournoi.").into());
    }
    let ladder = stages::open_ladder(&mut *db, tournament).await?;
    if tournament.state != domain::TournamentState::RegistrationOpen && ladder.is_none() {
        return Err(ConflictCode::RegistrationClosed.into());
    }
    let (subject, name) = Subject::read(&mut *db, kind, input).await?;
    let organizer = tournament.grants(StaffRole::Organizer);
    let invited = tournament.registration_mode == RegistrationMode::Invite;
    if !organizer && (invited || !subject.is_represented_by(&mut *db, me, input).await?) {
        return Err(Refusal::Forbidden.into());
    }
    let previous = previous(&mut *db, tournament.id, &subject).await?;
    let roster = match &input.members {
        Some(members) => chosen_roster(&mut *db, tournament, subject.player(), subject.team(), members).await?,
        None => default_roster(&mut *db, tournament, &subject).await?,
    };
    let state = if !organizer && tournament.registration_mode == RegistrationMode::Approval {
        EntryState::Pending
    } else if is_full(&mut *db, tournament).await? {
        EntryState::Waitlisted
    } else if ladder.is_some() {
        EntryState::Active
    } else {
        EntryState::Accepted
    };
    let id = previous.unwrap_or_else(fresh);
    query!(
        "INSERT INTO entries (id, tournament_id, kind, player_id, team_id, display_name, state) VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (id) DO UPDATE SET display_name = excluded.display_name, state = excluded.state, state_reason = NULL, seed = NULL,
             checked_in_at = NULL, created_at = now(), updated_at = now()",
        id.0,
        tournament.id.0,
        kind.as_str(),
        subject.player().map(|id| id.0),
        subject.team().map(|id| id.0),
        name,
        state.as_str()
    )
    .execute(&mut *db)
    .await?;
    write_roster(&mut *db, tournament.id, id, &roster).await?;
    if let (EntryState::Active, Some(stage)) = (state, &ladder) {
        ladder::join(db, stage, id).await?;
    }
    Ok(id)
}

/// Inscription retirée avant le démarrage, que l'on réutilise : la base n'en garde qu'une par joueur ou équipe.
async fn previous(db: &mut PgConnection, tournament: TournamentId, subject: &Subject) -> Result<Option<EntryId>> {
    let row = query!(
        r#"SELECT e.id AS "id: EntryId", e.state = 'withdrawn' AND NOT EXISTS (SELECT 1 FROM stage_entries s WHERE s.entry_id = e.id) AS "reusable!"
           FROM entries e WHERE e.tournament_id = $1 AND (e.player_id = $2 OR e.team_id = $3)"#,
        tournament.0,
        subject.player().map(|id| id.0),
        subject.team().map(|id| id.0)
    );
    match row.fetch_optional(db).await? {
        None => Ok(None),
        Some(row) if row.reusable => Ok(Some(row.id)),
        Some(_) => Err(ConflictCode::PlayerAlreadyEntered.into()),
    }
}

async fn is_full(db: &mut PgConnection, tournament: &Tournament) -> Result<bool> {
    match tournament.capacity {
        None => Ok(false),
        Some(capacity) => Ok(accepted(db, tournament.id).await? >= i64::from(capacity)),
    }
}

// ── Rosters ─────────────────────────────────────────────────────────────────

/// Le joueur seul, ou les membres actifs de l'équipe pour ce jeu.
async fn default_roster(db: &mut PgConnection, tournament: &Tournament, subject: &Subject) -> Result<Roster> {
    Ok(match subject {
        Subject::Solo(player) => Roster::from([(*player, RosterRole::Starter)]),
        Subject::Coop => Roster::new(),
        Subject::Team(team) => {
            let members = teams::players_for(db, *team, tournament.game_id).await?;
            let (substitutes, starters): (Vec<_>, Vec<_>) =
                members.into_iter().partition(|(_, role)| *role == TeamRole::Substitute);
            let starters = starters.into_iter().map(|(player, _)| (player, RosterRole::Starter));
            let substitutes = substitutes.into_iter().take(tournament.ruleset.substitutes as usize);
            starters.chain(substitutes.map(|(player, _)| (player, RosterRole::Substitute))).collect()
        }
    })
}

async fn chosen_roster(
    db: &mut PgConnection,
    tournament: &Tournament,
    solo: Option<PlayerId>,
    team: Option<TeamId>,
    members: &[MemberInput],
) -> Result<Roster> {
    let available: Option<HashSet<PlayerId>> = match team {
        Some(team) => {
            Some(teams::players_for(&mut *db, team, tournament.game_id).await?.into_iter().map(|(player, _)| player).collect())
        }
        None => None,
    };
    let ids: Vec<PlayerId> = members.iter().map(|member| member.player_id).collect();
    let known = query_scalar!(r#"SELECT id AS "id: PlayerId" FROM players WHERE id = ANY ($1)"#, &ids as _).fetch_all(db).await?;
    let known: HashSet<PlayerId> = known.into_iter().collect();
    let mut roster = Roster::new();
    let mut substitutes = 0;
    for (i, member) in members.iter().enumerate() {
        let id = member.player_id;
        substitutes += u32::from(member.role == RosterRole::Substitute);
        let detail = if roster.insert(id, member.role).is_some() {
            "Joueur en double."
        } else if available.as_ref().is_some_and(|available| !available.contains(&id)) {
            "Ce joueur n'est pas un membre actif de l'équipe."
        } else if solo.is_some_and(|solo| solo != id) {
            "Un participant solo ne compte que son joueur."
        } else if !known.contains(&id) {
            "Joueur inconnu."
        } else if member.role == RosterRole::Substitute && substitutes > tournament.ruleset.substitutes {
            "Trop de remplaçants."
        } else {
            continue;
        };
        return Err(Refusal::field(format!("/members/{i}"), detail).into());
    }
    if solo.is_some_and(|solo| roster.get(&solo) != Some(&RosterRole::Starter)) {
        return Err(Refusal::field("/members", "Un participant solo est son seul titulaire.").into());
    }
    Ok(roster)
}

async fn write_roster(db: &mut PgConnection, tournament: TournamentId, entry: EntryId, roster: &Roster) -> Result<()> {
    let players: Vec<PlayerId> = roster.keys().copied().collect();
    let roles: Vec<String> = roster.values().map(ToString::to_string).collect();
    let taken = query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM entry_members WHERE tournament_id = $1 AND player_id = ANY ($2) AND active AND entry_id <> $3) AS "taken!""#,
        tournament.0,
        &players as _,
        entry.0
    );
    if taken.fetch_one(&mut *db).await? {
        return Err(ConflictCode::PlayerAlreadyEntered
            .because("Un joueur du roster est déjà inscrit avec un autre participant.")
            .into());
    }
    query!("DELETE FROM entry_members WHERE entry_id = $1", entry.0).execute(&mut *db).await?;
    query!(
        "INSERT INTO entry_members (entry_id, tournament_id, player_id, role)
         SELECT $1, $2, n.player, n.role FROM unnest($3::uuid[], $4::text[]) AS n (player, role)",
        entry.0,
        tournament.0,
        &players as _,
        &roles
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Un joueur ne change son roster qu'avant le démarrage ; un organisateur, tant que le participant joue.
pub fn require_open_roster(tournament: &Locked<Tournament>, entry: &Entry) -> Result<(), Refusal> {
    if !tournament.grants(StaffRole::Organizer) {
        tournament.not_started()?;
    }
    if entry.state.is_out() || tournament.state.is_over() {
        return Err(ConflictCode::TournamentLocked.because("Ce participant ne joue plus."));
    }
    Ok(())
}

pub async fn set_roster(
    db: &mut PgConnection,
    tournament: &Locked<Tournament>,
    entry: &Entry,
    members: &[MemberInput],
) -> Result<()> {
    require_open_roster(tournament, entry)?;
    let roster = chosen_roster(&mut *db, tournament, entry.player_id, entry.team_id, members).await?;
    write_roster(&mut *db, tournament.id, entry.id, &roster).await?;
    query!("UPDATE entries SET updated_at = now() WHERE id = $1", entry.id.0).execute(db).await?;
    Ok(())
}

// ── Seeds ───────────────────────────────────────────────────────────────────

pub async fn set_seeds(db: &mut PgConnection, tournament: NotStarted<'_>, order: SeedOrder) -> Result<()> {
    let accepted = query_scalar!(
        r#"SELECT id AS "id: EntryId" FROM entries WHERE tournament_id = $1 AND state IN ('accepted', 'checked_in') ORDER BY created_at, id"#,
        tournament.id.0
    )
    .fetch_all(&mut *db)
    .await?;
    write_seeds(db, tournament.id, &order.arrange(accepted)?).await
}

pub async fn seeds(db: &mut PgConnection, tournament: TournamentId) -> Result<Vec<Seeded>> {
    let rows = query!(
        r#"SELECT seed AS "seed!", id AS "id: EntryId", display_name FROM entries WHERE tournament_id = $1 AND seed IS NOT NULL ORDER BY seed"#,
        tournament.0
    );
    let rows = rows.fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|row| Seeded { seed: row.seed, entry: EntryRef { id: row.id, display_name: row.display_name } })
        .collect())
}

async fn write_seeds(db: &mut PgConnection, tournament: TournamentId, entries: &[EntryId]) -> Result<()> {
    query!("UPDATE entries SET seed = NULL WHERE tournament_id = $1 AND seed IS NOT NULL", tournament.0)
        .execute(&mut *db)
        .await?;
    query!(
        "UPDATE entries e SET seed = n.seed, updated_at = now() FROM unnest($2::uuid[]) WITH ORDINALITY AS n (id, seed)
         WHERE e.id = n.id AND e.tournament_id = $1",
        tournament.0,
        entries as _
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Au démarrage : clôt le pointage, fige noms et rosters et numérote les seeds.
pub(crate) async fn settle(db: &mut PgConnection, tournament: NotStarted<'_>) -> Result<()> {
    let id = tournament.id;
    if let Some(check_in) = tournament.check_in {
        if check_in.closes_at.0 > OffsetDateTime::now_utc() {
            return Err(ConflictCode::InvalidTransition.because("Le pointage n'est pas terminé.").into());
        }
        query!(
            "WITH absent AS (UPDATE entries SET state = 'withdrawn', state_reason = 'Absent au pointage', seed = NULL, updated_at = now()
                             WHERE tournament_id = $1 AND state = 'accepted' RETURNING id)
             UPDATE entry_members SET active = false WHERE entry_id IN (SELECT id FROM absent)",
            id.0
        )
        .execute(&mut *db)
        .await?;
    }
    let short = query_scalar!(
        "SELECT e.display_name FROM entries e WHERE e.tournament_id = $1 AND e.state IN ('accepted', 'checked_in')
           AND (SELECT count(*) FROM entry_members m WHERE m.entry_id = e.id AND m.role = 'starter') < $2 ORDER BY e.created_at LIMIT 10",
        id.0,
        i64::from(tournament.ruleset.roster_size)
    )
    .fetch_all(&mut *db)
    .await?;
    if !short.is_empty() {
        return Err(ConflictCode::NotEnoughEntries.because(format!("Rosters incomplets : {}.", short.join(", "))).into());
    }
    query!(
        "UPDATE entries e SET state = 'active', updated_at = now(),
                display_name = COALESCE((SELECT handle FROM players WHERE id = e.player_id), (SELECT name FROM teams WHERE id = e.team_id), e.display_name)
         WHERE e.tournament_id = $1 AND e.state IN ('accepted', 'checked_in')",
        id.0
    )
    .execute(&mut *db)
    .await?;
    let entries = by_seed(&mut *db, id).await?;
    write_seeds(db, id, &entries).await
}

/// Participants actifs, par seed ; ceux qui n'en ont pas suivent, par inscription.
pub(crate) async fn by_seed(db: &mut PgConnection, tournament: TournamentId) -> Result<Vec<EntryId>> {
    let rows = query_scalar!(
        r#"SELECT id AS "id: EntryId" FROM entries WHERE tournament_id = $1 AND state = 'active' ORDER BY seed NULLS LAST, created_at, id"#,
        tournament.0
    );
    Ok(rows.fetch_all(db).await?)
}

// ── États ───────────────────────────────────────────────────────────────────

/// Change l'état d'un participant (`domain.md`, § 5.2). Les droits sont déjà vérifiés.
pub async fn transition(
    db: &mut PgConnection,
    tournament: &Locked<Tournament>,
    entry: &Entry,
    to: EntryState,
    reason: Option<&str>,
) -> Result<()> {
    if !entry.state.allows(to) {
        return Err(ConflictCode::InvalidTransition.into());
    }
    if to == EntryState::Disqualified && reason.is_none() {
        return Err(Refusal::field("/reason", "Motif obligatoire.").into());
    }
    if entry.state.is_playing() {
        let running = tournament.running()?;
        // Sa place a pu être prise depuis sa disqualification.
        if to == EntryState::Active && is_full(&mut *db, tournament).await? {
            return Err(full().into());
        }
        set_state(&mut *db, entry.id, to, reason).await?;
        return match to {
            EntryState::Active => competition::reinstate(db, running, entry.id).await,
            _ => competition::withdraw(db, running, entry.id).await,
        };
    }
    let ladder: Option<Stage> = stages::open_ladder(&mut *db, tournament).await?;
    if ladder.is_none() {
        tournament.not_started()?;
    }
    match to {
        EntryState::Accepted => {
            if is_full(&mut *db, tournament).await? {
                return Err(full().into());
            }
            if let Some(stage) = &ladder {
                set_state(&mut *db, entry.id, EntryState::Active, reason).await?;
                return ladder::join(db, stage, entry.id).await;
            }
        }
        EntryState::CheckedIn => {
            check_window(tournament)?;
            query!("UPDATE entries SET checked_in_at = now() WHERE id = $1", entry.id.0).execute(&mut *db).await?;
        }
        EntryState::Rejected | EntryState::Withdrawn => {
            query!("UPDATE entries SET seed = NULL WHERE id = $1", entry.id.0).execute(&mut *db).await?;
            query!("UPDATE entry_members SET active = false WHERE entry_id = $1", entry.id.0).execute(&mut *db).await?;
        }
        _ => {}
    }
    set_state(db, entry.id, to, reason).await
}

fn full() -> Refusal {
    ConflictCode::InvalidTransition.because("La capacité du tournoi est atteinte.")
}

async fn set_state(db: &mut PgConnection, id: EntryId, state: EntryState, reason: Option<&str>) -> Result<()> {
    query!("UPDATE entries SET state = $2, state_reason = $3, updated_at = now() WHERE id = $1", id.0, state.as_str(), reason)
        .execute(db)
        .await?;
    Ok(())
}

/// Un organisateur peut pointer quelqu'un hors de la fenêtre.
fn check_window(tournament: &Tournament) -> Result<(), Refusal> {
    let Some(check_in) = tournament.check_in else {
        return Err(ConflictCode::InvalidTransition.because("Ce tournoi n'a pas de pointage."));
    };
    let now = OffsetDateTime::now_utc();
    if tournament.grants(StaffRole::Organizer) || (check_in.opens_at.0 <= now && now < check_in.closes_at.0) {
        Ok(())
    } else {
        Err(ConflictCode::InvalidTransition.because("Le pointage n'est pas ouvert."))
    }
}
