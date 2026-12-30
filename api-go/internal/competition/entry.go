package competition

import (
	"context"
	"errors"
	"fmt"
	"math/rand/v2"
	"slices"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

type RosterMember struct {
	PlayerID uuid.UUID `json:"player_id"`
	Role     string    `json:"role"`
}

type EntryInput struct {
	PlayerID    *uuid.UUID     `json:"player_id"`
	TeamID      *uuid.UUID     `json:"team_id"`
	DisplayName *string        `json:"display_name"`
	Members     []RosterMember `json:"members"` // nil : roster par défaut
}

// SeedsInput fixe un ordre, à la main ou au hasard.
type SeedsInput struct {
	Method   string      `json:"method"`
	EntryIDs []uuid.UUID `json:"entry_ids"`
}

func (i SeedsInput) order(entries []uuid.UUID) ([]uuid.UUID, error) {
	if i.Method == "random" {
		shuffled := slices.Clone(entries)
		rand.Shuffle(len(shuffled), func(a, b int) { shuffled[a], shuffled[b] = shuffled[b], shuffled[a] })
		return shuffled, nil
	}
	if len(i.EntryIDs) != len(entries) || len(without(entries, i.EntryIDs)) > 0 {
		return nil, problem.At("/entry_ids", "Donner chaque participant, une seule fois.")
	}
	return i.EntryIDs, nil
}

// Controls est vrai si l'auteur peut agir pour ce participant (domain.md, § 7).
func Controls(ctx context.Context, q *db.Queries, me *auth.Identity, entry db.Entry) (bool, error) {
	if me == nil || me.Player == nil {
		return false, nil
	}
	switch entry.Kind {
	case "solo":
		return *entry.PlayerID == *me.Player, nil
	case "team":
		return q.LeadsTeam(ctx, db.LeadsTeamParams{TeamID: *entry.TeamID, PlayerID: *me.Player})
	}
	members, err := q.MembersOf(ctx, []uuid.UUID{entry.ID})
	return slices.ContainsFunc(members, func(m db.MembersOfRow) bool { return m.PlayerID == *me.Player }), err
}

func (l *Locked) controls(ctx context.Context, id uuid.UUID) (bool, error) {
	entry, err := l.Q.GetEntry(ctx, id)
	if err != nil {
		return false, NotFound(err)
	}
	return Controls(ctx, l.Q, l.me, entry)
}

// SlotOf rend la place que l'auteur représente dans une rencontre, 0 s'il n'y joue pas.
func SlotOf(ctx context.Context, q *db.Queries, me *auth.Identity, m *Match) (int, error) {
	for _, slot := range m.Slots {
		if slot.EntryID == nil {
			continue
		}
		entry, err := q.GetEntry(ctx, *slot.EntryID)
		if err != nil {
			return 0, err
		}
		if mine, err := Controls(ctx, q, me, entry); err != nil || mine {
			return slot.Number, err
		}
	}
	return 0, nil
}

// ── Inscription ─────────────────────────────────────────────────────────────

// Register inscrit un participant, par lui-même ou par l'organisation (domain.md, § 5.2).
func (l *Locked) Register(ctx context.Context, input EntryInput) (uuid.UUID, error) {
	entry := db.Entry{ID: db.NewID(), Kind: l.Participation}
	missing := ""
	switch l.Participation {
	case "solo":
		if entry.PlayerID = input.PlayerID; input.PlayerID == nil {
			missing = "/player_id"
		}
	case "team":
		if entry.TeamID = input.TeamID; input.TeamID == nil {
			missing = "/team_id"
		}
	default:
		if input.DisplayName == nil {
			missing = "/display_name"
		}
	}
	if missing != "" {
		return uuid.Nil, problem.At(missing, "Champ obligatoire pour ce tournoi.")
	}
	ladder, err := l.runningLadder(ctx)
	if err != nil {
		return uuid.Nil, err
	}
	if l.State != "registration_open" && ladder == nil {
		return uuid.Nil, problem.Conflict("registration-closed")
	}
	if entry.DisplayName, err = l.entryName(ctx, input); err != nil {
		return uuid.Nil, err
	}
	organizer := l.Allows(Organizers)
	if !organizer {
		mine := slices.ContainsFunc(input.Members, func(m RosterMember) bool { return l.me.Plays(m.PlayerID) })
		if entry.Kind != "coop" {
			if mine, err = Controls(ctx, l.Q, l.me, entry); err != nil {
				return uuid.Nil, err
			}
		}
		if !mine || l.RegistrationMode == "invite" {
			return uuid.Nil, problem.Forbidden()
		}
	}
	previous, err := l.previousEntry(ctx, entry)
	if err != nil {
		return uuid.Nil, err
	}
	roster, err := l.roster(ctx, entry, input.Members)
	if err != nil {
		return uuid.Nil, err
	}
	full, err := l.full(ctx)
	if err != nil {
		return uuid.Nil, err
	}
	switch {
	case !organizer && l.RegistrationMode == "approval":
		entry.State = "pending"
	case full:
		entry.State = "waitlisted"
	case ladder != nil:
		entry.State = "active"
	default:
		entry.State = "accepted"
	}
	if previous != nil {
		entry.ID = *previous
		err = l.Q.RenewEntry(ctx, db.RenewEntryParams{ID: entry.ID, DisplayName: entry.DisplayName, State: entry.State})
	} else {
		err = l.Q.CreateEntry(ctx, db.CreateEntryParams{
			ID: entry.ID, TournamentID: l.ID, Kind: entry.Kind, PlayerID: entry.PlayerID, TeamID: entry.TeamID, DisplayName: entry.DisplayName, State: entry.State,
		})
	}
	if err != nil {
		return uuid.Nil, err
	}
	if err := l.writeRoster(ctx, entry.ID, roster); err != nil {
		return uuid.Nil, err
	}
	if entry.State == "active" {
		return entry.ID, l.joinLadder(ctx, *ladder, entry.ID)
	}
	return entry.ID, nil
}

func (l *Locked) entryName(ctx context.Context, input EntryInput) (string, error) {
	switch l.Participation {
	case "solo":
		player, err := l.Q.GetPlayer(ctx, *input.PlayerID)
		if errors.Is(err, pgx.ErrNoRows) {
			return "", problem.At("/player_id", "Joueur inconnu.")
		}
		return player.Handle, err
	case "team":
		row, err := l.Q.GetTeam(ctx, *input.TeamID)
		if errors.Is(err, pgx.ErrNoRows) || err == nil && row.Team.ArchivedAt != nil {
			return "", problem.At("/team_id", "Équipe inconnue ou dissoute.")
		}
		return row.Team.Name, err
	}
	return *input.DisplayName, nil
}

// previousEntry rend l'inscription retirée à reprendre. Un joueur déjà inscrit, refusé ou qui a joué ne revient pas.
func (l *Locked) previousEntry(ctx context.Context, entry db.Entry) (*uuid.UUID, error) {
	row, err := l.Q.PreviousEntry(ctx, db.PreviousEntryParams{TournamentID: l.ID, PlayerID: entry.PlayerID, TeamID: entry.TeamID})
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if row.State != "withdrawn" || row.Played {
		return nil, problem.Conflict("player-already-entered")
	}
	return &row.ID, nil
}

func (l *Locked) full(ctx context.Context) (bool, error) {
	if l.Capacity == nil {
		return false, nil
	}
	count, err := l.Q.CountAccepted(ctx, l.ID)
	return count >= *l.Capacity, err
}

// ── Roster ──────────────────────────────────────────────────────────────────

func (l *Locked) roster(ctx context.Context, entry db.Entry, input []RosterMember) ([]RosterMember, error) {
	var available []RosterMember
	if entry.TeamID != nil {
		var err error
		if available, err = l.teamPlayers(ctx, *entry.TeamID); err != nil {
			return nil, err
		}
	}
	if input == nil {
		return l.defaultRoster(entry, available), nil
	}
	players := make([]uuid.UUID, len(input))
	for i, member := range input {
		players[i] = member.PlayerID
	}
	known, err := l.Q.KnownPlayers(ctx, players)
	if err != nil {
		return nil, err
	}
	substitutes := 0
	for i, member := range input {
		if member.Role == "substitute" {
			substitutes++
		}
		detail := ""
		switch {
		case slices.Contains(players[:i], member.PlayerID):
			detail = "Joueur en double."
		case entry.TeamID != nil && !slices.ContainsFunc(available, func(m RosterMember) bool { return m.PlayerID == member.PlayerID }):
			detail = "Ce joueur n'est pas un membre actif de l'équipe."
		case entry.PlayerID != nil && member.PlayerID != *entry.PlayerID:
			detail = "Un participant solo ne compte que son joueur."
		case !slices.Contains(known, member.PlayerID):
			detail = "Joueur inconnu."
		case member.Role == "substitute" && substitutes > l.Rules.Substitutes:
			detail = "Trop de remplaçants."
		}
		if detail != "" {
			return nil, problem.At(fmt.Sprintf("/members/%d", i), detail)
		}
	}
	if entry.PlayerID != nil && !slices.Equal(input, []RosterMember{{*entry.PlayerID, "starter"}}) {
		return nil, problem.At("/members", "Un participant solo est son seul titulaire.")
	}
	return input, nil
}

// defaultRoster : le joueur seul, ou les membres actifs de l'équipe.
func (l *Locked) defaultRoster(entry db.Entry, available []RosterMember) []RosterMember {
	if entry.PlayerID != nil {
		return []RosterMember{{*entry.PlayerID, "starter"}}
	}
	var starters, substitutes []RosterMember
	for _, member := range available {
		if member.Role == "substitute" {
			substitutes = append(substitutes, member)
		} else {
			starters = append(starters, RosterMember{member.PlayerID, "starter"})
		}
	}
	return append(starters, substitutes[:min(l.Rules.Substitutes, len(substitutes))]...)
}

// teamPlayers donne les membres actifs ; un rôle propre au jeu l'emporte sur le rôle général.
func (l *Locked) teamPlayers(ctx context.Context, team uuid.UUID) ([]RosterMember, error) {
	rows, err := l.Q.TeamPlayers(ctx, db.TeamPlayersParams{TeamID: team, GameID: l.GameID})
	var players []RosterMember
	for _, row := range rows {
		i := slices.IndexFunc(players, func(m RosterMember) bool { return m.PlayerID == row.PlayerID })
		if i < 0 {
			players = append(players, RosterMember(row))
		} else {
			players[i].Role = row.Role
		}
	}
	return players, err
}

func (l *Locked) writeRoster(ctx context.Context, entry uuid.UUID, roster []RosterMember) error {
	rows := make([]db.CreateRosterParams, len(roster))
	players := make([]uuid.UUID, len(roster))
	for i, member := range roster {
		rows[i] = db.CreateRosterParams{EntryID: entry, TournamentID: l.ID, PlayerID: member.PlayerID, Role: member.Role}
		players[i] = member.PlayerID
	}
	taken, err := l.Q.AlreadyEntered(ctx, db.AlreadyEnteredParams{TournamentID: l.ID, Players: players, EntryID: entry})
	if err != nil {
		return err
	}
	if taken {
		return problem.New(409, "player-already-entered", "Un joueur du roster est déjà inscrit avec un autre participant.")
	}
	if err := l.Q.DeleteRoster(ctx, entry); err != nil {
		return err
	}
	_, err = l.Q.CreateRoster(ctx, rows)
	return err
}

// RequireRosterAccess : l'organisation à tout moment, le participant avant le démarrage.
func (l *Locked) RequireRosterAccess(ctx context.Context, entry db.Entry) error {
	if !l.Allows(Organizers) {
		mine, err := Controls(ctx, l.Q, l.me, entry)
		if err != nil {
			return err
		}
		if !mine {
			return problem.Forbidden()
		}
		if err := l.RequireNotStarted(); err != nil {
			return err
		}
	}
	gone := entry.State == "rejected" || entry.State == "withdrawn" || entry.State == "disqualified"
	if gone || l.State == "completed" || l.State == "cancelled" {
		return problem.New(409, "tournament-locked", "Ce participant ne joue plus.")
	}
	return nil
}

func (l *Locked) SetRoster(ctx context.Context, entry db.Entry, members []RosterMember) error {
	if members == nil {
		members = []RosterMember{}
	}
	roster, err := l.roster(ctx, entry, members)
	if err != nil {
		return err
	}
	if err := l.writeRoster(ctx, entry.ID, roster); err != nil {
		return err
	}
	return l.Q.TouchEntry(ctx, entry.ID)
}

// ── État d'un participant ───────────────────────────────────────────────────

var entryMoves = map[string][]string{
	"pending":      {"accepted", "waitlisted", "rejected", "withdrawn"},
	"waitlisted":   {"accepted", "withdrawn"},
	"accepted":     {"checked_in", "withdrawn"},
	"checked_in":   {"withdrawn"},
	"active":       {"withdrawn", "disqualified"},
	"disqualified": {"active"},
}

// MoveEntry change l'état d'un participant (domain.md, § 5.2).
func (l *Locked) MoveEntry(ctx context.Context, entry db.Entry, to string, reason *string) error {
	organizer := l.Allows(Organizers)
	if !organizer {
		mine, err := Controls(ctx, l.Q, l.me, entry)
		if err != nil {
			return err
		}
		if !mine || to != "checked_in" && to != "withdrawn" {
			return problem.Forbidden()
		}
	}
	if !slices.Contains(entryMoves[entry.State], to) {
		return problem.Conflict("invalid-transition")
	}
	if to == "disqualified" && reason == nil {
		return problem.At("/reason", "Motif obligatoire.")
	}
	ladder, err := l.runningLadder(ctx)
	if err != nil {
		return err
	}
	playing := entry.State == "active" || entry.State == "disqualified"
	if playing {
		err = l.RequireRunning()
	} else if ladder == nil {
		err = l.RequireNotStarted()
	}
	if err != nil {
		return err
	}
	change := db.SetEntryStateParams{ID: entry.ID, State: to, StateReason: reason}
	switch to {
	case "accepted", "active":
		full, err := l.full(ctx)
		if err != nil {
			return err
		}
		if full {
			return problem.Transition("La capacité du tournoi est atteinte.")
		}
		if ladder != nil {
			change.State = "active" // un ladder en cours n'attend pas de départ
		}
	case "checked_in":
		if err := l.requireCheckIn(organizer); err != nil {
			return err
		}
	case "rejected", "withdrawn":
		if !playing {
			change.DropSeed = true
			if err := l.Q.RetireRoster(ctx, entry.ID); err != nil {
				return err
			}
		}
	}
	if err := l.Q.SetEntryState(ctx, change); err != nil {
		return err
	}
	switch {
	case to == "active":
		return l.reinstate(ctx, entry.ID)
	case playing:
		return l.withdraw(ctx, entry.ID)
	case change.State == "active":
		return l.joinLadder(ctx, *ladder, entry.ID)
	}
	return nil
}

func (l *Locked) requireCheckIn(organizer bool) error {
	if l.CheckInOpensAt == nil || l.CheckInClosesAt == nil {
		return problem.Transition("Ce tournoi n'a pas de pointage.")
	}
	if !organizer && (l.now.Before(*l.CheckInOpensAt) || !l.now.Before(*l.CheckInClosesAt)) {
		return problem.Transition("Le pointage n'est pas ouvert.")
	}
	return nil
}

// ── Têtes de série ──────────────────────────────────────────────────────────

// Seed fixe l'ordre des participants acceptés avant le démarrage.
func (l *Locked) Seed(ctx context.Context, input SeedsInput) error {
	accepted, err := l.Q.EntriesToSeed(ctx, db.EntriesToSeedParams{TournamentID: l.ID, States: []string{"accepted", "checked_in"}})
	if err != nil {
		return err
	}
	order, err := input.order(accepted)
	if err != nil {
		return err
	}
	return l.writeSeeds(ctx, order)
}

func (l *Locked) writeSeeds(ctx context.Context, entries []uuid.UUID) error {
	if err := l.Q.ClearSeeds(ctx, l.ID); err != nil {
		return err
	}
	return l.Q.WriteSeeds(ctx, db.WriteSeedsParams{TournamentID: l.ID, Ids: entries})
}
