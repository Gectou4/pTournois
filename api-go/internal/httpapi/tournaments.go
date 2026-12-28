package httpapi

import (
	"encoding/json"
	"net/http"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/db"
)

type tournamentView struct {
	ID            uuid.UUID  `json:"id"`
	Slug          string     `json:"slug"`
	Name          string     `json:"name"`
	Game          gameView   `json:"game"`
	Participation string     `json:"participation"`
	State         string     `json:"state"`
	Capacity      *int       `json:"capacity"`
	EntryCount    int        `json:"entry_count"`
	StartsAt      *time.Time `json:"starts_at"`
	Version       int        `json:"version"`
}

type tournamentDetail struct {
	tournamentView
	Description      string                  `json:"description"`
	Ruleset          json.RawMessage         `json:"ruleset"`
	RegistrationMode string                  `json:"registration_mode"`
	CheckIn          *competition.CheckIn    `json:"check_in"`
	CancelReason     *string                 `json:"cancel_reason"`
	Stages           []competition.StageView `json:"stages"`
	StartedAt        *time.Time              `json:"started_at"`
	CompletedAt      *time.Time              `json:"completed_at"`
}

func viewTournament(row db.GetTournamentRow) tournamentView {
	t := row.Tournament
	return tournamentView{
		t.ID, t.Slug, t.Name, gameView{t.GameID, row.GameName, row.GameAbbreviation}, t.Participation, t.State, t.Capacity, row.EntryCount, utc(t.StartsAt), t.Version,
	}
}

func (s *Server) listTournaments(c *call) (*reply, error) {
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	after, id, err := c.afterDate()
	if err != nil {
		return nil, err
	}
	rows, err := s.store.ListTournaments(c.ctx(), db.ListTournamentsParams{
		SeeDrafts: c.me.Is(auth.TournamentAdmin), Me: auth.AccountID(c.me), Q: c.search(), State: c.text("state"), GameID: c.uuid("game_id"),
		After: after, AfterID: id, Rows: c.limit() + 1,
	})
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(),
		func(row db.ListTournamentsRow) tournamentView { return viewTournament(db.GetTournamentRow(row)) },
		func(row db.ListTournamentsRow) []string { return dateKey(row.Tournament.CreatedAt, row.Tournament.ID) }))
}

func (c *call) tournament(id uuid.UUID) (*reply, error) {
	row, err := c.store.GetTournament(c.ctx(), id)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	t := row.Tournament
	detail := tournamentDetail{
		tournamentView: viewTournament(row), Description: t.Description, Ruleset: t.Ruleset, RegistrationMode: t.RegistrationMode, CancelReason: t.CancelReason,
		Stages: []competition.StageView{}, StartedAt: utc(t.StartedAt), CompletedAt: utc(t.CompletedAt),
	}
	if t.CheckInOpensAt != nil && t.CheckInClosesAt != nil {
		detail.CheckIn = &competition.CheckIn{OpensAt: t.CheckInOpensAt.UTC(), ClosesAt: t.CheckInClosesAt.UTC()}
	}
	ruleset, err := competition.ParseRuleset(t.Ruleset)
	if err != nil {
		return nil, err
	}
	stages, err := c.store.ListStages(c.ctx(), id)
	if err != nil {
		return nil, err
	}
	for _, stage := range stages {
		view, err := competition.ViewStage(stage.Stage, stage.EntryCount, ruleset)
		if err != nil {
			return nil, err
		}
		detail.Stages = append(detail.Stages, view)
	}
	return versioned(detail, t.Version)
}

// change modifie le tournoi du chemin, avec l'un de ces rôles.
func (c *call) change(id uuid.UUID, roles []string, work func(*competition.Locked) error) error {
	return c.competition.Change(c.ctx(), c.me, id, func(t *competition.Locked) error {
		if err := t.Require(roles); err != nil {
			return err
		}
		return work(t)
	})
}

func (s *Server) createTournament(c *call) (*reply, error) {
	var input competition.TournamentInput
	if err := c.body(&input); err != nil {
		return nil, err
	}
	id, err := s.competition.Create(c.ctx(), c.me.Account, input)
	if err != nil {
		return nil, err
	}
	response, err := c.tournament(id)
	return created(response, err, "/tournaments/"+id.String())
}

func (s *Server) getTournament(c *call) (*reply, error) {
	id := c.id("tournament_id")
	if _, err := s.competition.Read(c.ctx(), c.me, id); err != nil {
		return nil, err
	}
	return c.tournament(id)
}

func (s *Server) updateTournament(c *call) (*reply, error) {
	id := c.id("tournament_id")
	if err := c.change(id, competition.Organizers, func(t *competition.Locked) error {
		var input struct {
			Name             *string                        `json:"name"`
			Slug             *string                        `json:"slug"`
			Description      *string                        `json:"description"`
			GameID           *uuid.UUID                     `json:"game_id"`
			Participation    *string                        `json:"participation"`
			Ruleset          map[string]json.RawMessage     `json:"ruleset"`
			RegistrationMode *string                        `json:"registration_mode"`
			Capacity         optional[*int]                 `json:"capacity"`
			CheckIn          optional[*competition.CheckIn] `json:"check_in"`
			StartsAt         optional[*time.Time]           `json:"starts_at"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		if err := c.checkVersion(t.Version); err != nil {
			return err
		}
		patch := competition.TournamentPatch{
			Name: input.Name, Slug: input.Slug, Description: input.Description, GameID: input.GameID, Participation: input.Participation,
			RegistrationMode: input.RegistrationMode, Capacity: input.Capacity.pointer(), CheckIn: input.CheckIn.pointer(), StartsAt: input.StartsAt.pointer(),
		}
		if input.GameID != nil || input.Participation != nil || input.Ruleset != nil {
			if err := t.RequireRulesOpen(c.ctx(), input.Participation); err != nil {
				return err
			}
		}
		if input.Ruleset != nil {
			var err error
			if patch.Ruleset, err = s.mergeRuleset(t.Ruleset, input.Ruleset); err != nil {
				return err
			}
		}
		return t.Update(c.ctx(), patch)
	}); err != nil {
		return nil, err
	}
	return c.tournament(id)
}

// mergeRuleset applique une modification partielle ; `null` retire un champ.
func (s *Server) mergeRuleset(stored json.RawMessage, patch map[string]json.RawMessage) (json.RawMessage, error) {
	merged := map[string]json.RawMessage{}
	if err := json.Unmarshal(stored, &merged); err != nil {
		return nil, err
	}
	for name, value := range patch {
		merged[name] = value
	}
	for name, value := range merged {
		if string(value) == "null" {
			delete(merged, name)
		}
	}
	encoded, err := json.Marshal(merged)
	if err != nil {
		return nil, err
	}
	return encoded, s.contract.CheckRuleset(encoded)
}

func (s *Server) deleteTournament(c *call) (*reply, error) {
	if err := c.change(c.id("tournament_id"), competition.Owner, func(t *competition.Locked) error { return t.Delete(c.ctx()) }); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

type transition struct {
	To     string  `json:"to"`
	Reason *string `json:"reason"`
}

func (s *Server) transitionTournament(c *call) (*reply, error) {
	id := c.id("tournament_id")
	if err := c.change(id, competition.Organizers, func(t *competition.Locked) error {
		var input transition
		if err := c.body(&input); err != nil {
			return err
		}
		return t.Move(c.ctx(), input.To, input.Reason)
	}); err != nil {
		return nil, err
	}
	return c.tournament(id)
}

// ── Équipe d'organisation ───────────────────────────────────────────────────

type staffView struct {
	AccountID uuid.UUID  `json:"account_id"`
	Player    *playerRef `json:"player"`
	Role      string     `json:"role"`
}

func viewStaff(row db.ListStaffRow) staffView {
	view := staffView{AccountID: row.AccountID, Role: row.Role}
	if row.PlayerID != nil {
		view.Player = &playerRef{*row.PlayerID, *row.Handle}
	}
	return view
}

func (s *Server) listStaff(c *call) (*reply, error) {
	tournament, err := s.competition.Read(c.ctx(), c.me, c.id("tournament_id"))
	if err != nil {
		return nil, err
	}
	if err := tournament.Require(competition.Referees); err != nil {
		return nil, err
	}
	rows, err := s.store.ListStaff(c.ctx(), db.ListStaffParams{TournamentID: tournament.ID})
	if err != nil {
		return nil, err
	}
	return ok(list[staffView]{each(rows, viewStaff)})
}

func (s *Server) setStaff(c *call) (*reply, error) {
	var staff staffView
	if err := c.change(c.id("tournament_id"), competition.Owner, func(t *competition.Locked) error {
		var input struct {
			Role string `json:"role"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		account := c.id("account_id")
		if err := t.SetStaff(c.ctx(), account, input.Role); err != nil {
			return err
		}
		rows, err := t.Q.ListStaff(c.ctx(), db.ListStaffParams{TournamentID: t.ID, AccountID: &account})
		if err == nil {
			staff = viewStaff(rows[0])
		}
		return err
	}); err != nil {
		return nil, err
	}
	return ok(staff)
}

func (s *Server) removeStaff(c *call) (*reply, error) {
	if err := s.competition.Change(c.ctx(), c.me, c.id("tournament_id"), func(t *competition.Locked) error {
		return t.RemoveStaff(c.ctx(), c.id("account_id"))
	}); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

// ── Participants ────────────────────────────────────────────────────────────

type entryView struct {
	ID           uuid.UUID     `json:"id"`
	TournamentID uuid.UUID     `json:"tournament_id"`
	Kind         string        `json:"kind"`
	PlayerID     *uuid.UUID    `json:"player_id"`
	TeamID       *uuid.UUID    `json:"team_id"`
	DisplayName  string        `json:"display_name"`
	State        string        `json:"state"`
	StateReason  *string       `json:"state_reason"`
	Seed         *int          `json:"seed"`
	FinalRank    *int          `json:"final_rank"`
	Members      []rosterEntry `json:"members"`
	CreatedAt    time.Time     `json:"created_at"`
}

type rosterEntry struct {
	Player playerRef `json:"player"`
	Role   string    `json:"role"`
}

// viewEntries lit les rosters de plusieurs participants en une requête.
func (c *call) viewEntries(rows []db.Entry) (func(db.Entry) entryView, error) {
	members, err := c.store.MembersOf(c.ctx(), each(rows, func(e db.Entry) uuid.UUID { return e.ID }))
	if err != nil {
		return nil, err
	}
	rosters := map[uuid.UUID][]rosterEntry{}
	for _, m := range members {
		rosters[m.EntryID] = append(rosters[m.EntryID], rosterEntry{playerRef{m.PlayerID, m.Handle}, m.Role})
	}
	return func(e db.Entry) entryView {
		return entryView{
			e.ID, e.TournamentID, e.Kind, e.PlayerID, e.TeamID, e.DisplayName, e.State, e.StateReason, e.Seed, e.FinalRank,
			append([]rosterEntry{}, rosters[e.ID]...), e.CreatedAt.UTC(),
		}
	}, nil
}

func (c *call) entry(id uuid.UUID) (*reply, error) {
	row, err := c.store.GetEntry(c.ctx(), id)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	view, err := c.viewEntries([]db.Entry{row})
	if err != nil {
		return nil, err
	}
	return ok(view(row))
}

func (s *Server) listEntries(c *call) (*reply, error) {
	tournament, err := s.competition.Read(c.ctx(), c.me, c.id("tournament_id"))
	if err != nil {
		return nil, err
	}
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	after, id, err := c.afterDate()
	if err != nil {
		return nil, err
	}
	rows, err := s.store.ListEntries(c.ctx(), db.ListEntriesParams{
		TournamentID: tournament.ID, State: c.text("state"), After: after, AfterID: id, Rows: c.limit() + 1,
	})
	if err != nil {
		return nil, err
	}
	view, err := c.viewEntries(rows)
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(), view, func(e db.Entry) []string { return dateKey(e.CreatedAt, e.ID) }))
}

func (s *Server) createEntry(c *call) (*reply, error) {
	var id uuid.UUID
	if err := s.competition.Change(c.ctx(), c.me, c.id("tournament_id"), func(t *competition.Locked) error {
		var input competition.EntryInput
		err := c.body(&input)
		if err == nil {
			id, err = t.Register(c.ctx(), input)
		}
		return err
	}); err != nil {
		return nil, err
	}
	response, err := c.entry(id)
	return created(response, err, "/entries/"+id.String())
}

type seedView struct {
	Seed  int                  `json:"seed"`
	Entry competition.EntryRef `json:"entry"`
}

func (s *Server) setSeeds(c *call) (*reply, error) {
	id := c.id("tournament_id")
	if err := c.change(id, competition.Organizers, func(t *competition.Locked) error {
		var input competition.SeedsInput
		if err := c.body(&input); err != nil {
			return err
		}
		if err := t.RequireNotStarted(); err != nil {
			return err
		}
		return t.Seed(c.ctx(), input)
	}); err != nil {
		return nil, err
	}
	rows, err := s.store.ListSeeds(c.ctx(), id)
	if err != nil {
		return nil, err
	}
	return ok(list[seedView]{each(rows, func(row db.ListSeedsRow) seedView {
		return seedView{row.Seed, competition.EntryRef{ID: row.ID, DisplayName: row.DisplayName}}
	})})
}

func (s *Server) getEntry(c *call) (*reply, error) {
	tournament, err := s.store.EntryTournament(c.ctx(), c.id("entry_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	if _, err := s.competition.Read(c.ctx(), c.me, tournament); err != nil {
		return nil, err
	}
	return c.entry(c.id("entry_id"))
}

// changeEntry modifie un participant ; les droits se vérifient dans work.
func (c *call) changeEntry(work func(*competition.Locked, db.Entry) error) (*reply, error) {
	id := c.id("entry_id")
	tournament, err := c.store.EntryTournament(c.ctx(), id)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	if err := c.competition.Change(c.ctx(), c.me, tournament, func(t *competition.Locked) error {
		entry, err := t.Q.GetEntry(c.ctx(), id)
		if err != nil {
			return competition.NotFound(err)
		}
		return work(t, entry)
	}); err != nil {
		return nil, err
	}
	return c.entry(id)
}

func (s *Server) setRoster(c *call) (*reply, error) {
	return c.changeEntry(func(t *competition.Locked, entry db.Entry) error {
		if err := t.RequireRosterAccess(c.ctx(), entry); err != nil {
			return err
		}
		var input struct {
			Members []competition.RosterMember `json:"members"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		return t.SetRoster(c.ctx(), entry, input.Members)
	})
}

func (s *Server) transitionEntry(c *call) (*reply, error) {
	return c.changeEntry(func(t *competition.Locked, entry db.Entry) error {
		var input transition
		if err := c.body(&input); err != nil {
			return err
		}
		return t.MoveEntry(c.ctx(), entry, input.To, input.Reason)
	})
}
