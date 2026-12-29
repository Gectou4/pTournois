package competition

import (
	"context"
	"encoding/json"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// maxTotal : `match_slots.score` est un entier de 32 bits.
const maxTotal = 1<<31 - 1

func (l *Locked) Match(ctx context.Context, stage, id uuid.UUID) (*Match, error) {
	return LoadMatch(ctx, l.Q, stage, id)
}

func (l *Locked) Schedule(ctx context.Context, m *Match, at *time.Time) error {
	if m.State == "completed" || m.State == "cancelled" {
		return problem.Conflict("invalid-transition")
	}
	return l.Q.ScheduleMatch(ctx, db.ScheduleMatchParams{ID: m.ID, ScheduledAt: at})
}

func (l *Locked) Start(ctx context.Context, m *Match) error {
	if err := m.requireOpenStage(); err != nil {
		return err
	}
	switch m.State {
	case "ready":
	case "pending":
		return problem.Conflict("match-not-ready")
	default:
		return problem.Conflict("invalid-transition")
	}
	if err := l.Q.StartMatch(ctx, m.ID); err != nil {
		return err
	}
	return l.Q.MarkRunning(ctx, m.StageID)
}

// ReportInput est le score proposé par un camp.
type ReportInput struct {
	Games       []GameInput `json:"games"`
	EvidenceURL *string     `json:"evidence_url"`
	Note        string      `json:"note"`
}

// Report enregistre le score proposé par un camp ; deux scores identiques terminent la rencontre (domain.md, § 5.4).
func (l *Locked) Report(ctx context.Context, m *Match, slot int, input ReportInput) error {
	if err := m.requireOpenStage(); err != nil {
		return err
	}
	if !m.inPlay() {
		if m.State == "completed" {
			return problem.Conflict("invalid-transition")
		}
		return problem.Conflict("match-not-ready")
	}
	if l.Rules.EvidenceRequired && input.EvidenceURL == nil {
		return problem.At("/evidence_url", "Une capture est exigée.")
	}
	if err := l.checkGames(ctx, m, input.Games); err != nil {
		return err
	}
	if err := l.checkResult(ctx, m, played(input.Games)); err != nil {
		return err
	}
	games, err := json.Marshal(input.Games)
	if err != nil {
		return err
	}
	if err := l.Q.DeleteReport(ctx, db.DeleteReportParams{MatchID: m.ID, Slot: slot}); err != nil {
		return err
	}
	if err := l.Q.CreateReport(ctx, db.CreateReportParams{
		ID: db.NewID(), MatchID: m.ID, Slot: slot, AccountID: &l.me.Account, Games: games, EvidenceUrl: input.EvidenceURL, Note: input.Note,
	}); err != nil {
		return err
	}
	reports, err := l.Q.ListReports(ctx, m.ID)
	if err != nil {
		return err
	}
	state := "reported"
	for _, report := range reports {
		var other []GameInput
		if err := json.Unmarshal(report.Games, &other); err != nil {
			return fmt.Errorf("score proposé illisible : %w", err)
		}
		if !slices.EqualFunc(other, input.Games, func(a, b GameInput) bool { return slices.EqualFunc(a.Values, b.Values, same) }) {
			state = "disputed"
		}
	}
	if state == "reported" && len(reports) > 1 && l.Rules.Confirmation == "opponent" {
		return l.Record(ctx, m, played(input.Games), input.Games, l.now)
	}
	return l.Q.SetMatchState(ctx, db.SetMatchStateParams{ID: m.ID, State: state})
}

// checkGames contrôle les cartes, les choix des joueurs et les totaux.
func (l *Locked) checkGames(ctx context.Context, m *Match, games []GameInput) error {
	if err := l.Q.ShareGame(ctx, l.GameID); err != nil {
		return err
	}
	totals := map[int]int{}
	for i, game := range games {
		for slot, value := range game.Values {
			if value != nil {
				totals[slot] += *value
			}
		}
		if game.MapID != nil {
			known, err := l.Q.KnownMaps(ctx, db.KnownMapsParams{GameID: l.GameID, Ids: []uuid.UUID{*game.MapID}})
			if err != nil {
				return err
			}
			if len(known) == 0 {
				return problem.At(fmt.Sprintf("/games/%d/map_id", i), "Carte absente de ce jeu.")
			}
		}
		if len(game.OptionIDs) > 0 && len(game.OptionIDs) != len(m.Slots) {
			return problem.At(fmt.Sprintf("/games/%d/option_ids", i), "Un choix attendu par place.")
		}
		var chosen []uuid.UUID
		for _, option := range game.OptionIDs {
			if option != nil {
				chosen = append(chosen, *option)
			}
		}
		if chosen == nil {
			continue
		}
		known, err := l.Q.KnownOptions(ctx, db.KnownOptionsParams{GameID: l.GameID, Kind: l.Rules.OptionKind, Ids: chosen})
		if err != nil {
			return err
		}
		for slot, option := range game.OptionIDs {
			if option != nil && !slices.Contains(known, *option) {
				return problem.At(fmt.Sprintf("/games/%d/option_ids/%d", i, slot), "Choix non prévu par ce tournoi.")
			}
		}
	}
	for _, total := range totals {
		if total > maxTotal {
			return engine.ErrInvalidResult
		}
	}
	return nil
}

// checkResult essaie un résultat sans l'enregistrer.
func (l *Locked) checkResult(ctx context.Context, m *Match, result engine.Result) error {
	stage, err := l.Stage(ctx, m.StageID)
	if err != nil {
		return err
	}
	if isLadder(stage) {
		_, err := l.scoreDuel(m, result)
		return err
	}
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	_, err = board.engine.Record(m.Key, result)
	return err
}

// SetResult est la décision d'un arbitre, qui peut corriger une rencontre terminée.
func (l *Locked) SetResult(ctx context.Context, m *Match, games []GameInput, forfeits []int) error {
	if games == nil {
		return l.Record(ctx, m, engine.Result{Forfeits: slices.Sorted(slices.Values(forfeits))}, nil, l.now)
	}
	if err := l.checkGames(ctx, m, games); err != nil {
		return err
	}
	return l.Record(ctx, m, played(games), games, l.now)
}

// Record termine une rencontre à la date donnée et fait avancer l'étape. games est nil pour un forfait.
func (l *Locked) Record(ctx context.Context, m *Match, result engine.Result, games []GameInput, at time.Time) error {
	stage, err := l.Stage(ctx, m.StageID)
	if err != nil {
		return err
	}
	if err := requireOpen(stage); err != nil {
		return err
	}
	if isLadder(stage) {
		err = l.recordDuel(ctx, m, result, at, false)
	} else {
		err = l.recordInStage(ctx, stage, m, result, at)
	}
	if err != nil {
		return err
	}
	if err := l.writeGames(ctx, m.ID, games); err != nil {
		return err
	}
	if m.State == "completed" {
		// Une correction change la version même si l'issue reste la même.
		if err := l.Q.TouchMatch(ctx, m.ID); err != nil {
			return err
		}
	}
	if err := l.Q.MarkRunning(ctx, stage.ID); err != nil || !isLadder(stage) {
		return err
	}
	return l.replay(ctx, stage)
}

func (l *Locked) recordInStage(ctx context.Context, stage db.Stage, m *Match, result engine.Result, at time.Time) error {
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	if m.State == "completed" {
		if err := board.requireIdle(m.Key); err != nil {
			return err
		}
	}
	if _, err := board.engine.Record(m.Key, result); err != nil {
		return err
	}
	return board.save(ctx, l.Q, at)
}

func (l *Locked) writeGames(ctx context.Context, match uuid.UUID, games []GameInput) error {
	if err := l.Q.DeleteGames(ctx, match); err != nil || len(games) == 0 {
		return err
	}
	var rows []db.CreateGamesParams
	var results []db.CreateGameResultsParams
	for i, game := range games {
		rows = append(rows, db.CreateGamesParams{MatchID: match, Number: i + 1, MapID: game.MapID})
		for slot, value := range game.Values {
			result := db.CreateGameResultsParams{MatchID: match, GameNumber: i + 1, Slot: slot + 1, Value: value}
			if len(game.OptionIDs) > 0 {
				result.OptionID = game.OptionIDs[slot]
			}
			results = append(results, result)
		}
	}
	if _, err := l.Q.CreateGames(ctx, rows); err != nil {
		return err
	}
	_, err := l.Q.CreateGameResults(ctx, results)
	return err
}

// Reset rend une rencontre jouable : elle perd son score, proposé ou validé.
func (l *Locked) Reset(ctx context.Context, m *Match) error {
	stage, err := l.Stage(ctx, m.StageID)
	if err != nil {
		return err
	}
	if err := requireOpen(stage); err != nil {
		return err
	}
	if !m.inPlay() && m.State != "completed" {
		return problem.Conflict("invalid-transition")
	}
	if _, recorded := m.result(); !recorded && m.State == "completed" {
		return problem.Transition("Un bye ou un forfait dû à un retrait ne se rouvre pas.")
	}
	if isLadder(stage) {
		if err := l.clearMatch(ctx, m, "ready"); err != nil {
			return err
		}
		if err := l.forfeitWithdrawn(ctx, stage); err != nil {
			return err
		}
		return l.replay(ctx, stage)
	}
	if m.State != "completed" {
		return l.clearMatch(ctx, m, "ready")
	}
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	if err := board.requireIdle(m.Key); err != nil {
		return err
	}
	if _, err := board.engine.Reopen(m.Key); err != nil {
		return err
	}
	return board.save(ctx, l.Q, l.now)
}

// CancelMatch retire une rencontre de ladder du calcul des cotes ; sa position dans le rejeu est conservée.
func (l *Locked) CancelMatch(ctx context.Context, m *Match) error {
	stage, err := l.Stage(ctx, m.StageID)
	if err != nil {
		return err
	}
	if err := requireOpen(stage); err != nil {
		return err
	}
	if !isLadder(stage) || m.State == "cancelled" {
		return problem.Transition("Seule une rencontre de ladder s'annule.")
	}
	if err := l.clearMatch(ctx, m, "cancelled"); err != nil {
		return err
	}
	return l.replay(ctx, stage)
}

// RequireReason exige un motif pour modifier une rencontre terminée.
func (m *Match) RequireReason(reason *string) error {
	if m.State == "completed" && reason == nil {
		return problem.At("/reason", "Motif obligatoire pour une rencontre terminée.")
	}
	return nil
}

// LogCorrection garde la trace d'une rencontre terminée puis modifiée.
func (l *Locked) LogCorrection(ctx context.Context, before *Match, reason *string) error {
	if before.State != "completed" || reason == nil {
		return nil
	}
	after, err := l.Match(ctx, before.StageID, before.ID)
	if err != nil {
		return err
	}
	previous, err := before.outcomeJSON()
	if err != nil {
		return err
	}
	current, err := after.outcomeJSON()
	if err != nil {
		return err
	}
	return l.Q.CreateCorrection(ctx, db.CreateCorrectionParams{
		ID: db.NewID(), MatchID: before.ID, AccountID: &l.me.Account, Previous: previous, Current: current, Reason: *reason,
	})
}

func (m *Match) outcomeJSON() (json.RawMessage, error) {
	view := m.View()
	return json.Marshal(map[string]any{"state": view.State, "outcome": view.Outcome, "slots": view.Slots, "games": view.Games})
}

// Veto bannit ou choisit une carte, dans l'ordre fixé par le ruleset.
func (l *Locked) Veto(ctx context.Context, m *Match, slot int, mapID uuid.UUID) error {
	if err := m.requireOpenStage(); err != nil {
		return err
	}
	if m.State != "ready" && m.State != "live" {
		return problem.Conflict("match-not-ready")
	}
	step := len(m.Vetoes)
	if step >= len(l.Rules.Veto) || l.Rules.Veto[step] == "decider" {
		return problem.Transition("Le choix des cartes est terminé.")
	}
	action, side, _ := strings.Cut(l.Rules.Veto[step], "_")
	if (side == "a") != (slot == 1) {
		return problem.Conflict("not-your-turn")
	}
	left := slices.DeleteFunc(slices.Clone(l.Rules.MapPool), func(id uuid.UUID) bool {
		return slices.ContainsFunc(m.Vetoes, func(v db.MatchVeto) bool { return v.MapID == id })
	})
	if !slices.Contains(left, mapID) {
		return problem.At("/map_id", "Carte absente de la sélection ou déjà utilisée.")
	}
	if err := l.Q.CreateVeto(ctx, db.CreateVetoParams{MatchID: m.ID, Step: step + 1, Slot: &slot, Action: action, MapID: mapID}); err != nil {
		return err
	}
	left = without(left, []uuid.UUID{mapID})
	if step+1 < len(l.Rules.Veto) && l.Rules.Veto[step+1] == "decider" && len(left) > 0 {
		if err := l.Q.CreateVeto(ctx, db.CreateVetoParams{MatchID: m.ID, Step: step + 2, Action: "decider", MapID: left[0]}); err != nil {
			return err
		}
	}
	return l.Q.TouchMatch(ctx, m.ID)
}

// ── Retraits en cours de tournoi ────────────────────────────────────────────

// withdraw retire un participant des étapes ouvertes : ses rencontres restantes sont perdues par forfait.
func (l *Locked) withdraw(ctx context.Context, entry uuid.UUID) error {
	stages, err := l.Q.OpenStagesOf(ctx, entry)
	if err != nil {
		return err
	}
	for _, stage := range stages {
		switch {
		case stage.State == "pending":
			err = l.setStatus(ctx, stage, entry, engine.Withdrawn)
		case isLadder(stage):
			err = l.leaveLadder(ctx, stage, entry)
		default:
			var board *board
			if board, err = load(ctx, l.Q, stage, l.Rules); err != nil {
				return err
			}
			if _, err = board.engine.Withdraw(entry.String()); err != nil {
				return err
			}
			err = board.save(ctx, l.Q, l.now)
		}
		if err != nil {
			return err
		}
	}
	return nil
}

func (l *Locked) setStatus(ctx context.Context, stage db.Stage, entry uuid.UUID, status engine.EntryStatus) error {
	return l.Q.SetStageEntryStatus(ctx, db.SetStageEntryStatusParams{StageID: stage.ID, EntryID: entry, Status: string(status)})
}

func (l *Locked) leaveLadder(ctx context.Context, stage db.Stage, entry uuid.UUID) error {
	if err := l.setStatus(ctx, stage, entry, engine.Withdrawn); err != nil {
		return err
	}
	if err := l.Q.CancelChallenges(ctx, db.CancelChallengesParams{StageID: stage.ID, EntryID: &entry}); err != nil {
		return err
	}
	if err := l.forfeitWithdrawn(ctx, stage); err != nil {
		return err
	}
	return l.replay(ctx, stage)
}

// reinstate annule une disqualification, si ses forfaits n'ont pas encore servi.
func (l *Locked) reinstate(ctx context.Context, entry uuid.UUID) error {
	stages, err := l.Q.OpenStagesOf(ctx, entry)
	if err != nil {
		return err
	}
	if len(stages) == 0 {
		excluded, err := l.Q.ExcludedFromOpenStage(ctx, entry)
		if err != nil {
			return err
		}
		if excluded {
			return problem.New(409, "stage-locked", "Cette étape a été générée sans ce participant : il faut d'abord annuler sa génération.")
		}
		return problem.New(409, "stage-complete", "L'étape de ce participant est terminée.")
	}
	for _, stage := range stages {
		switch {
		case stage.State == "pending":
			err = l.setStatus(ctx, stage, entry, engine.Active)
		case isLadder(stage):
			err = l.returnToLadder(ctx, stage, entry)
		default:
			err = l.returnToStage(ctx, stage, entry)
		}
		if err != nil {
			return err
		}
	}
	return nil
}

func (l *Locked) returnToLadder(ctx context.Context, stage db.Stage, entry uuid.UUID) error {
	if err := l.setStatus(ctx, stage, entry, engine.Active); err != nil {
		return err
	}
	matches, err := LoadMatches(ctx, l.Q, db.ListMatchesParams{StageID: stage.ID, EntryID: &entry})
	if err != nil {
		return err
	}
	for _, m := range matches {
		if m.has(entry, true) {
			if err := l.clearMatch(ctx, m, "ready"); err != nil {
				return err
			}
		}
	}
	if err := l.forfeitWithdrawn(ctx, stage); err != nil {
		return err
	}
	return l.replay(ctx, stage)
}

func (l *Locked) returnToStage(ctx context.Context, stage db.Stage, entry uuid.UUID) error {
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	for key, m := range board.matches {
		if m.has(entry, true) {
			if err := board.requireIdle(key); err != nil {
				return err
			}
		}
	}
	if _, err := board.engine.Reinstate(entry.String()); err != nil {
		return err
	}
	return board.save(ctx, l.Q, l.now)
}
