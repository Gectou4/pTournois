package httpapi

import (
	"encoding/json"
	"net/http"
	"strconv"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

func (s *Server) createStage(c *call) (*reply, error) {
	var id uuid.UUID
	if err := c.change(c.id("tournament_id"), competition.Organizers, func(t *competition.Locked) error {
		var input competition.StageInput
		if err := c.body(&input); err != nil {
			return err
		}
		if err := t.RequireNotStarted(); err != nil {
			return err
		}
		var err error
		id, err = t.AddStage(c.ctx(), input)
		return err
	}); err != nil {
		return nil, err
	}
	response, err := c.stage(id)
	return created(response, err, "/stages/"+id.String())
}

func (c *call) stage(id uuid.UUID) (*reply, error) {
	row, err := c.store.GetStage(c.ctx(), id)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	tournament, err := c.store.GetTournament(c.ctx(), row.Stage.TournamentID)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	ruleset, err := competition.ParseRuleset(tournament.Tournament.Ruleset)
	if err != nil {
		return nil, err
	}
	view, err := competition.ViewStage(row.Stage, row.EntryCount, ruleset)
	if err != nil {
		return nil, err
	}
	return versioned(view, view.Version)
}

// readStage rend l'étape du chemin si son tournoi est visible, échéances appliquées.
func (c *call) readStage() (*competition.Tournament, db.Stage, error) {
	row, err := c.store.GetStage(c.ctx(), c.id("stage_id"))
	if err != nil {
		return nil, row.Stage, competition.NotFound(err)
	}
	tournament, err := c.competition.Read(c.ctx(), c.me, row.Stage.TournamentID)
	return tournament, row.Stage, err
}

func (s *Server) getStage(c *call) (*reply, error) {
	if _, _, err := c.readStage(); err != nil {
		return nil, err
	}
	return c.stage(c.id("stage_id"))
}

// changeStage modifie l'étape du chemin, relue sous verrou.
func (c *call) changeStage(roles []string, work func(*competition.Locked, db.Stage) error) error {
	row, err := c.store.GetStage(c.ctx(), c.id("stage_id"))
	if err != nil {
		return competition.NotFound(err)
	}
	return c.change(row.Stage.TournamentID, roles, func(t *competition.Locked) error {
		stage, err := t.Stage(c.ctx(), row.Stage.ID)
		if err != nil {
			return err
		}
		return work(t, stage)
	})
}

func (s *Server) replaceStage(c *call) (*reply, error) {
	if err := c.changeStage(competition.Organizers, func(t *competition.Locked, stage db.Stage) error {
		var input competition.StageInput
		if err := c.body(&input); err != nil {
			return err
		}
		if err := c.checkVersion(stage.Version); err != nil {
			return err
		}
		return t.ReplaceStage(c.ctx(), stage, input)
	}); err != nil {
		return nil, err
	}
	return c.stage(c.id("stage_id"))
}

func (s *Server) deleteStage(c *call) (*reply, error) {
	if err := c.changeStage(competition.Organizers, func(t *competition.Locked, stage db.Stage) error {
		if err := t.RequireNotStarted(); err != nil {
			return err
		}
		return t.DeleteStage(c.ctx(), stage)
	}); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

func (s *Server) transitionStage(c *call) (*reply, error) {
	if err := c.changeStage(competition.Organizers, func(t *competition.Locked, stage db.Stage) error {
		var input transition
		if err := c.body(&input); err != nil {
			return err
		}
		if err := t.RequireRunning(); err != nil {
			return err
		}
		return t.MoveStage(c.ctx(), stage, input.To)
	}); err != nil {
		return nil, err
	}
	return c.stage(c.id("stage_id"))
}

func (s *Server) getStageSeeds(c *call) (*reply, error) {
	if _, _, err := c.readStage(); err != nil {
		return nil, err
	}
	return c.stageSeeds()
}

func (c *call) stageSeeds() (*reply, error) {
	stage, err := c.store.GetStage(c.ctx(), c.id("stage_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	rows, err := c.store.ListStageEntries(c.ctx(), stage.Stage.ID)
	if err != nil {
		return nil, err
	}
	seeds := []seedView{}
	for _, row := range rows {
		// Avant la génération, un retiré n'a plus de place dans l'ordre.
		if stage.Stage.State != "pending" || row.Status != "withdrawn" {
			seeds = append(seeds, seedView{row.Seed, competition.EntryRef{ID: row.EntryID, DisplayName: row.DisplayName}})
		}
	}
	return ok(list[seedView]{seeds})
}

func (s *Server) setStageSeeds(c *call) (*reply, error) {
	if err := c.changeStage(competition.Organizers, func(t *competition.Locked, stage db.Stage) error {
		var input competition.SeedsInput
		if err := c.body(&input); err != nil {
			return err
		}
		return t.SeedStage(c.ctx(), stage, input)
	}); err != nil {
		return nil, err
	}
	return c.stageSeeds()
}

func (s *Server) generateRound(c *call) (*reply, error) {
	var round int
	if err := c.changeStage(competition.Organizers, func(t *competition.Locked, stage db.Stage) (err error) {
		if err := t.RequireRunning(); err != nil {
			return err
		}
		round, err = t.NextRound(c.ctx(), stage)
		return err
	}); err != nil {
		return nil, err
	}
	matches, err := c.matches(db.ListMatchesParams{StageID: c.id("stage_id"), Round: &round})
	if err != nil {
		return nil, err
	}
	return &reply{status: http.StatusCreated, body: list[competition.MatchView]{each(matches, (*competition.Match).View)}}, nil
}

func (s *Server) cancelRound(c *call) (*reply, error) {
	if err := c.changeStage(competition.Organizers, func(t *competition.Locked, stage db.Stage) error {
		if err := t.RequireRunning(); err != nil {
			return err
		}
		return t.CancelRound(c.ctx(), stage, c.round)
	}); err != nil {
		return nil, err
	}
	return none(http.StatusNoContent)
}

func (s *Server) getStandings(c *call) (*reply, error) {
	tournament, _, err := c.readStage()
	if err != nil {
		return nil, err
	}
	var view competition.StandingsView
	if err := s.store.Snapshot(c.ctx(), func(q *db.Queries) error {
		// Relue : une échéance a pu la faire avancer.
		row, err := q.GetStage(c.ctx(), c.id("stage_id"))
		if err != nil {
			return competition.NotFound(err)
		}
		view, err = competition.Standings(c.ctx(), q, row.Stage, tournament.Rules, time.Now())
		return err
	}); err != nil {
		return nil, err
	}
	return ok(view)
}

// ── Rencontres ──────────────────────────────────────────────────────────────

func (s *Server) listMatches(c *call) (*reply, error) {
	_, stage, err := c.readStage()
	if err != nil {
		return nil, err
	}
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	rows := c.limit() + 1
	filter := db.ListMatchesParams{StageID: stage.ID, State: c.text("state"), EntryID: c.uuid("entry_id"), Rows: &rows}
	if text := c.text("round"); text != nil {
		round, _ := strconv.Atoi(*text) // borné par le contrat
		filter.Round = &round
	}
	after, err := c.after(1)
	if err != nil {
		return nil, err
	}
	if after != nil {
		filter.After = &after[0]
	}
	matches, err := c.matches(filter)
	if err != nil {
		return nil, err
	}
	return ok(paginate(matches, c.limit(), (*competition.Match).View, func(m *competition.Match) []string { return []string{m.Sort} }))
}

// matches lit des rencontres et leurs manches, sans croiser un résultat en cours d'enregistrement.
func (c *call) matches(filter db.ListMatchesParams) (matches []*competition.Match, err error) {
	err = c.store.Snapshot(c.ctx(), func(q *db.Queries) error {
		matches, err = competition.LoadMatches(c.ctx(), q, filter)
		return err
	})
	return matches, err
}

func (c *call) loadMatch(stage uuid.UUID) (*competition.Match, error) {
	id := c.id("match_id")
	matches, err := c.matches(db.ListMatchesParams{StageID: stage, ID: &id})
	if err == nil && len(matches) == 0 {
		err = problem.NotFound()
	}
	if err != nil {
		return nil, err
	}
	return matches[0], nil
}

func (c *call) match() (*reply, error) {
	scope, err := c.store.MatchScope(c.ctx(), c.id("match_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	match, err := c.loadMatch(scope.StageID)
	if err != nil {
		return nil, err
	}
	return versioned(match.View(), match.Version)
}

func (s *Server) getMatch(c *call) (*reply, error) {
	scope, err := s.store.MatchScope(c.ctx(), c.id("match_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	if _, err := s.competition.Read(c.ctx(), c.me, scope.TournamentID); err != nil {
		return nil, err
	}
	return c.match()
}

// changeMatch modifie la rencontre du chemin ; les droits se vérifient dans work.
func (c *call) changeMatch(work func(*competition.Locked, *competition.Match) error) (*reply, error) {
	scope, err := c.store.MatchScope(c.ctx(), c.id("match_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	if err := c.competition.Change(c.ctx(), c.me, scope.TournamentID, func(t *competition.Locked) error {
		match, err := t.Match(c.ctx(), scope.StageID, c.id("match_id"))
		if err != nil {
			return err
		}
		if err := t.RequireRunning(); err != nil {
			// Les droits passent avant l'état : un tiers n'apprend rien du tournoi.
			if refused := t.Require(competition.Referees); refused != nil {
				return refused
			}
			return err
		}
		return work(t, match)
	}); err != nil {
		return nil, err
	}
	return c.match()
}

// referee réserve une modification aux arbitres.
func referee(work func(*competition.Locked, *competition.Match) error) func(*competition.Locked, *competition.Match) error {
	return func(t *competition.Locked, m *competition.Match) error {
		if err := t.Require(competition.Referees); err != nil {
			return err
		}
		return work(t, m)
	}
}

// slot rend la place de l'auteur, ou 403 s'il ne joue pas cette rencontre.
func (c *call) slot(t *competition.Locked, m *competition.Match) (int, error) {
	slot, err := competition.SlotOf(c.ctx(), t.Q, c.me, m)
	if err == nil && slot == 0 {
		err = problem.Forbidden()
	}
	return slot, err
}

func (s *Server) scheduleMatch(c *call) (*reply, error) {
	return c.changeMatch(referee(func(t *competition.Locked, m *competition.Match) error {
		var input struct {
			ScheduledAt *time.Time `json:"scheduled_at"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		if err := c.checkVersion(m.Version); err != nil {
			return err
		}
		return t.Schedule(c.ctx(), m, input.ScheduledAt)
	}))
}

func (s *Server) startMatch(c *call) (*reply, error) {
	return c.changeMatch(func(t *competition.Locked, m *competition.Match) error {
		if err := t.Require(competition.Referees); err != nil {
			// Un ladder vit sans arbitre : ses joueurs lancent eux-mêmes leurs rencontres.
			if m.Kind != "ladder" {
				return err
			}
			if _, err := c.slot(t, m); err != nil {
				return err
			}
		}
		return t.Start(c.ctx(), m)
	})
}

func (s *Server) transitionMatch(c *call) (*reply, error) {
	return c.changeMatch(referee(func(t *competition.Locked, m *competition.Match) error {
		var input transition
		if err := c.body(&input); err != nil {
			return err
		}
		return c.correct(t, m, input.Reason, func() error {
			if input.To == "ready" {
				return t.Reset(c.ctx(), m)
			}
			return t.CancelMatch(c.ctx(), m)
		})
	}))
}

// correct contrôle la version et le motif, puis garde la trace d'une rencontre terminée et modifiée.
func (c *call) correct(t *competition.Locked, m *competition.Match, reason *string, work func() error) error {
	if err := c.checkVersion(m.Version); err != nil {
		return err
	}
	if err := m.RequireReason(reason); err != nil {
		return err
	}
	if err := work(); err != nil {
		return err
	}
	return t.LogCorrection(c.ctx(), m, reason)
}

func (s *Server) setResult(c *call) (*reply, error) {
	return c.changeMatch(referee(func(t *competition.Locked, m *competition.Match) error {
		var input struct {
			Games    []competition.GameInput `json:"games"`
			Forfeits []int                   `json:"forfeits"`
			Reason   *string                 `json:"reason"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		return c.correct(t, m, input.Reason, func() error { return t.SetResult(c.ctx(), m, input.Games, input.Forfeits) })
	}))
}

type reportView struct {
	Slot        int             `json:"slot"`
	Games       json.RawMessage `json:"games"`
	EvidenceURL *string         `json:"evidence_url"`
	Note        string          `json:"note"`
	CreatedAt   time.Time       `json:"created_at"`
}

func (s *Server) listReports(c *call) (*reply, error) {
	scope, err := s.store.MatchScope(c.ctx(), c.id("match_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	tournament, err := s.competition.Read(c.ctx(), c.me, scope.TournamentID)
	if err != nil {
		return nil, err
	}
	if err := tournament.Require(competition.Referees); err != nil {
		match, missing := c.loadMatch(scope.StageID)
		if missing != nil {
			return nil, missing
		}
		slot, unreadable := competition.SlotOf(c.ctx(), s.store.Queries, c.me, match)
		if unreadable != nil {
			return nil, unreadable
		}
		if slot == 0 {
			return nil, err
		}
	}
	rows, err := s.store.ListReports(c.ctx(), c.id("match_id"))
	if err != nil {
		return nil, err
	}
	return ok(list[reportView]{each(rows, func(row db.ScoreReport) reportView {
		return reportView{row.Slot, row.Games, row.EvidenceUrl, row.Note, row.CreatedAt.UTC()}
	})})
}

func (s *Server) reportScore(c *call) (*reply, error) {
	return c.changeMatch(func(t *competition.Locked, m *competition.Match) error {
		slot, err := c.slot(t, m)
		if err != nil {
			return err
		}
		var input competition.ReportInput
		if err := c.body(&input); err != nil {
			return err
		}
		return t.Report(c.ctx(), m, slot, input)
	})
}

func (s *Server) vetoMap(c *call) (*reply, error) {
	return c.changeMatch(func(t *competition.Locked, m *competition.Match) error {
		slot, err := c.slot(t, m)
		if err != nil {
			return err
		}
		var input struct {
			MapID uuid.UUID `json:"map_id"`
		}
		if err := c.body(&input); err != nil {
			return err
		}
		return t.Veto(c.ctx(), m, slot, input.MapID)
	})
}

// ── Défis ───────────────────────────────────────────────────────────────────

type challengeView struct {
	ID              uuid.UUID            `json:"id"`
	StageID         uuid.UUID            `json:"stage_id"`
	Challenger      competition.EntryRef `json:"challenger"`
	Challenged      competition.EntryRef `json:"challenged"`
	AwaitingEntryID uuid.UUID            `json:"awaiting_entry_id"`
	State           string               `json:"state"`
	ProposedFor     time.Time            `json:"proposed_for"`
	Message         string               `json:"message"`
	ExpiresAt       *time.Time           `json:"expires_at"`
	MatchID         *uuid.UUID           `json:"match_id"`
	CreatedAt       time.Time            `json:"created_at"`
}

func viewChallenge(row db.ListChallengesRow) challengeView {
	r := row.Challenge
	return challengeView{
		r.ID, r.StageID, competition.EntryRef{ID: r.ChallengerEntryID, DisplayName: row.ChallengerName},
		competition.EntryRef{ID: r.ChallengedEntryID, DisplayName: row.ChallengedName}, r.AwaitingEntryID, r.State,
		r.ProposedFor.UTC(), r.Message, utc(r.ExpiresAt), r.MatchID, r.CreatedAt.UTC(),
	}
}

func (s *Server) listChallenges(c *call) (*reply, error) {
	_, stage, err := c.readStage()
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
	rows, err := s.store.ListChallenges(c.ctx(), db.ListChallengesParams{
		StageID: stage.ID, State: c.text("state"), EntryID: c.uuid("entry_id"), After: after, AfterID: id, Rows: c.limit() + 1,
	})
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(), viewChallenge, func(row db.ListChallengesRow) []string { return dateKey(row.Challenge.CreatedAt, row.Challenge.ID) }))
}

func (c *call) challenge(q *db.Queries, stage, id uuid.UUID) (db.ListChallengesRow, error) {
	rows, err := q.ListChallenges(c.ctx(), db.ListChallengesParams{StageID: stage, ID: &id, Rows: 1})
	if err != nil {
		return db.ListChallengesRow{}, err
	}
	if len(rows) == 0 {
		return db.ListChallengesRow{}, problem.NotFound()
	}
	return rows[0], nil
}

func (s *Server) getChallenge(c *call) (*reply, error) {
	scope, err := s.store.ChallengeScope(c.ctx(), c.id("challenge_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	if _, err := s.competition.Read(c.ctx(), c.me, scope.TournamentID); err != nil {
		return nil, err
	}
	row, err := c.challenge(s.store.Queries, scope.StageID, c.id("challenge_id"))
	if err != nil {
		return nil, err
	}
	return ok(viewChallenge(row))
}

func (s *Server) createChallenge(c *call) (*reply, error) {
	stage, err := s.store.GetStage(c.ctx(), c.id("stage_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	var row db.ListChallengesRow
	if err := s.competition.Change(c.ctx(), c.me, stage.Stage.TournamentID, func(t *competition.Locked) error {
		var input competition.ChallengeInput
		if err := c.body(&input); err != nil {
			return err
		}
		id, err := t.Challenge(c.ctx(), stage.Stage.ID, input)
		if err != nil {
			return err
		}
		row, err = c.challenge(t.Q, stage.Stage.ID, id)
		return err
	}); err != nil {
		return nil, err
	}
	return created(&reply{body: viewChallenge(row)}, nil, "/challenges/"+row.Challenge.ID.String())
}

func (s *Server) respondToChallenge(c *call) (*reply, error) {
	scope, err := s.store.ChallengeScope(c.ctx(), c.id("challenge_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	var row db.ListChallengesRow
	if err := s.competition.Change(c.ctx(), c.me, scope.TournamentID, func(t *competition.Locked) error {
		if row, err = c.challenge(t.Q, scope.StageID, c.id("challenge_id")); err != nil {
			return err
		}
		var input competition.ChallengeAnswer
		if err := c.body(&input); err != nil {
			return err
		}
		if err := t.Answer(c.ctx(), row.Challenge, input); err != nil {
			return err
		}
		row, err = c.challenge(t.Q, scope.StageID, row.Challenge.ID)
		return err
	}); err != nil {
		return nil, err
	}
	return ok(viewChallenge(row))
}
