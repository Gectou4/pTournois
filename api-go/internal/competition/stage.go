package competition

import (
	"context"
	"encoding/json"
	"errors"
	"slices"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

func (l *Locked) Stage(ctx context.Context, id uuid.UUID) (db.Stage, error) {
	row, err := l.Q.GetStage(ctx, id)
	return row.Stage, NotFound(err)
}

// neighbour rend l'étape voisine, nil s'il n'y en a pas.
func (l *Locked) neighbour(ctx context.Context, stage db.Stage, offset int) (*db.Stage, error) {
	next, err := l.Q.StageAt(ctx, db.StageAtParams{TournamentID: stage.TournamentID, Position: stage.Position + offset})
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, nil
	}
	return &next, err
}

func (l *Locked) setStageState(ctx context.Context, stage db.Stage, state string) error {
	return l.Q.SetStageState(ctx, db.SetStageStateParams{ID: stage.ID, State: state})
}

func requireOpen(stage db.Stage) error {
	switch stage.State {
	case "pending":
		return problem.Transition("L'étape n'est pas générée.")
	case "completed":
		return problem.Conflict("stage-complete")
	}
	return nil
}

// ── Description ─────────────────────────────────────────────────────────────

// AddStage ajoute une étape à la fin.
func (l *Locked) AddStage(ctx context.Context, input StageInput) (uuid.UUID, error) {
	stages, err := l.Q.ListStages(ctx, l.ID)
	if err != nil {
		return uuid.Nil, err
	}
	id := db.NewID()
	if err := createStage(ctx, l.Q, l.ID, id, len(stages)+1, input); err != nil {
		return uuid.Nil, err
	}
	return id, checkStage(input, l.Rules, nil, "")
}

func createStage(ctx context.Context, q *db.Queries, tournament, id uuid.UUID, position int, input StageInput) error {
	return q.CreateStage(ctx, db.CreateStageParams{
		ID: id, TournamentID: tournament, Position: position, Name: input.Name, Type: string(input.Type),
		Config: input.config(), Qualification: input.qualification(),
	})
}

// ReplaceStage modifie une étape qui n'est pas encore générée.
func (l *Locked) ReplaceStage(ctx context.Context, stage db.Stage, input StageInput) error {
	if stage.State != "pending" || l.State == "completed" || l.State == "cancelled" {
		return problem.Conflict("stage-locked")
	}
	if err := l.Q.UpdateStage(ctx, db.UpdateStageParams{
		ID: stage.ID, Name: input.Name, Type: string(input.Type), Config: input.config(), Qualification: input.qualification(),
	}); err != nil {
		return err
	}
	if l.State != "in_progress" {
		return checkStage(input, l.Rules, nil, "")
	}
	_, err := l.checkedStages(ctx, l.Rules)
	return err
}

// checkedStages rend les étapes enregistrées, contrôlées avec ce ruleset.
func (l *Locked) checkedStages(ctx context.Context, ruleset Ruleset) ([]db.Stage, error) {
	rows, err := l.Q.ListStages(ctx, l.ID)
	if err != nil {
		return nil, err
	}
	stages, inputs := make([]db.Stage, len(rows)), make([]StageInput, len(rows))
	for i, row := range rows {
		stages[i], inputs[i] = row.Stage, inputOf(row.Stage)
	}
	return stages, CheckStages(inputs, ruleset)
}

func (l *Locked) DeleteStage(ctx context.Context, stage db.Stage) error {
	if err := l.Q.DeleteStage(ctx, stage.ID); err != nil {
		return err
	}
	return l.Q.ShiftStages(ctx, db.ShiftStagesParams{TournamentID: l.ID, Position: stage.Position})
}

// ── Participants d'une étape ────────────────────────────────────────────────

// setStageSeeds remplace les participants ; les retirés suivent, sans se qualifier.
func (l *Locked) setStageSeeds(ctx context.Context, stage uuid.UUID, entries []uuid.UUID) error {
	rows, err := l.Q.ListStageEntries(ctx, stage)
	if err != nil {
		return err
	}
	var seeds []db.CreateStageEntriesParams
	add := func(entry uuid.UUID, status engine.EntryStatus) {
		seeds = append(seeds, db.CreateStageEntriesParams{StageID: stage, EntryID: entry, TournamentID: l.ID, Seed: len(seeds) + 1, Status: string(status)})
	}
	for _, entry := range entries {
		add(entry, engine.Active)
	}
	for _, row := range rows {
		if row.Status == string(engine.Withdrawn) && !slices.Contains(entries, row.EntryID) {
			add(row.EntryID, engine.Withdrawn)
		}
	}
	if err := l.Q.DeleteStageEntries(ctx, stage); err != nil {
		return err
	}
	_, err = l.Q.CreateStageEntries(ctx, seeds)
	return err
}

// playing donne les participants non retirés, par seed.
func (l *Locked) playing(ctx context.Context, stage uuid.UUID) ([]uuid.UUID, error) {
	rows, err := l.Q.ListStageEntries(ctx, stage)
	var entries []uuid.UUID
	for _, row := range rows {
		if row.Status != string(engine.Withdrawn) {
			entries = append(entries, row.EntryID)
		}
	}
	return entries, err
}

// SeedStage change l'ordre des participants d'une étape à venir.
func (l *Locked) SeedStage(ctx context.Context, stage db.Stage, input SeedsInput) error {
	if stage.State != "pending" || l.State == "completed" || l.State == "cancelled" {
		return problem.Conflict("stage-locked")
	}
	entries, err := l.playing(ctx, stage.ID)
	if err != nil {
		return err
	}
	if len(entries) == 0 {
		return problem.New(409, "stage-not-complete", "Les participants de cette étape ne sont pas encore connus.")
	}
	order, err := input.order(entries)
	if err != nil {
		return err
	}
	return l.setStageSeeds(ctx, stage.ID, order)
}

// ── Déroulement ─────────────────────────────────────────────────────────────

var stageMoves = map[string][]string{
	"pending": {"ready"}, "ready": {"pending", "completed"}, "running": {"completed"}, "completed": {"running"},
}

// MoveStage génère, annule, clôt ou rouvre une étape (domain.md, § 5.3).
func (l *Locked) MoveStage(ctx context.Context, stage db.Stage, to string) error {
	if !slices.Contains(stageMoves[stage.State], to) {
		return problem.Conflict("invalid-transition")
	}
	switch to {
	case "ready":
		return l.generate(ctx, stage)
	case "pending":
		return l.cancelGeneration(ctx, stage)
	case "completed":
		return l.close(ctx, stage)
	}
	return l.reopen(ctx, stage)
}

func (l *Locked) generate(ctx context.Context, stage db.Stage) error {
	previous, err := l.neighbour(ctx, stage, -1)
	if err != nil {
		return err
	}
	if previous != nil && previous.State != "completed" {
		return problem.New(409, "stage-not-complete", "L'étape précédente n'est pas terminée.")
	}
	entries, err := l.playing(ctx, stage.ID)
	if err != nil {
		return err
	}
	// Les retirés d'avant la génération n'entrent pas dans l'étape.
	if err := l.Q.DeleteStageEntries(ctx, stage.ID); err != nil {
		return err
	}
	if err := l.setStageSeeds(ctx, stage.ID, entries); err != nil {
		return err
	}
	if isLadder(stage) {
		err = l.openLadder(ctx, stage)
	} else {
		err = l.generateMatches(ctx, stage, entries)
	}
	if err != nil {
		return err
	}
	return l.setStageState(ctx, stage, "ready")
}

func (l *Locked) generateMatches(ctx context.Context, stage db.Stage, entries []uuid.UUID) error {
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	if err := l.checkTiers(stage, entries); err != nil {
		return err
	}
	if _, err := board.engine.Generate(); err != nil {
		return err
	}
	return board.save(ctx, l.Q, l.now)
}

// checkTiers joue l'arbre à blanc : une règle qui couperait un palier ne se découvrirait qu'à la clôture.
func (l *Locked) checkTiers(stage db.Stage, entries []uuid.UUID) error {
	kind := engine.StageType(stage.Type)
	rule, qualifies, err := parseRule(stage.Qualification)
	if err != nil || !qualifies || kind != engine.SingleElimination && kind != engine.DoubleElimination {
		return err
	}
	trial, err := engine.NewStage(kind, stage.Config, names(entries), l.Rules.engine())
	if err != nil {
		return err
	}
	matches, err := trial.Generate()
	if err != nil {
		return err
	}
	for _, m := range matches {
		_, err := trial.Record(m.Key, engine.Result{Forfeits: []int{2}})
		// Un bye ou une seconde finale annulée ne se joue pas.
		if err != nil && !errors.Is(err, engine.ErrMatchNotReady) {
			return err
		}
	}
	_, err = trial.Qualifiers(rule)
	return err
}

// started est vrai si une rencontre a commencé, ou a été corrigée depuis.
func (l *Locked) startedMatches(ctx context.Context, stage db.Stage, matches []*Match) (bool, error) {
	corrected, err := l.Q.CorrectedMatches(ctx, stage.ID)
	return slices.ContainsFunc(matches, func(m *Match) bool { return m.started() || slices.Contains(corrected, m.ID) }), err
}

func (l *Locked) cancelGeneration(ctx context.Context, stage db.Stage) error {
	matches, err := LoadMatches(ctx, l.Q, db.ListMatchesParams{StageID: stage.ID})
	if err != nil {
		return err
	}
	started, err := l.startedMatches(ctx, stage, matches)
	if err != nil {
		return err
	}
	if started {
		return problem.Transition("Une rencontre a déjà commencé.")
	}
	for _, clear := range []func(context.Context, uuid.UUID) error{
		l.Q.DeleteChallenges, l.Q.DeleteRatings, l.Q.ResetStageEntries, l.Q.DeleteGroups, l.Q.RecallExcluded,
	} {
		if err := clear(ctx, stage.ID); err != nil {
			return err
		}
	}
	// Un participant retiré entre-temps ne revient pas dans la nouvelle génération.
	entries, err := l.playing(ctx, stage.ID)
	if err != nil {
		return err
	}
	gone, err := l.Q.WithdrawnEntries(ctx, l.ID)
	if err != nil {
		return err
	}
	if err := l.setStageSeeds(ctx, stage.ID, without(entries, gone)); err != nil {
		return err
	}
	return l.setStageState(ctx, stage, "pending")
}

// close fige le classement et place les qualifiés dans l'étape suivante.
func (l *Locked) close(ctx context.Context, stage db.Stage) error {
	next, err := l.neighbour(ctx, stage, 1)
	if err != nil {
		return err
	}
	rule, _, err := parseRule(stage.Qualification)
	if err != nil {
		return err
	}
	qualify := l.closeMatches
	if isLadder(stage) {
		qualify = l.closeLadder
	}
	qualified, err := qualify(ctx, stage, next != nil, rule)
	if err != nil {
		return err
	}
	if err := l.storeStandings(ctx, stage); err != nil {
		return err
	}
	if err := l.setStageState(ctx, stage, "completed"); err != nil || next == nil {
		return err
	}
	gone, err := l.Q.WithdrawnEntries(ctx, l.ID)
	if err != nil {
		return err
	}
	if err := l.setStageSeeds(ctx, next.ID, without(ids(qualified), gone)); err != nil {
		return err
	}
	if err := l.Q.SplitQualified(ctx, db.SplitQualifiedParams{StageID: stage.ID, NextID: next.ID}); err != nil {
		return err
	}
	return l.Q.EliminateEntries(ctx, stage.ID)
}

func (l *Locked) closeMatches(ctx context.Context, stage db.Stage, qualifies bool, rule engine.Rule) ([]string, error) {
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return nil, err
	}
	if !board.engine.Complete() {
		return nil, engine.ErrStageNotComplete
	}
	if !qualifies {
		return nil, nil
	}
	return board.engine.Qualifiers(rule)
}

func (l *Locked) closeLadder(ctx context.Context, stage db.Stage, qualifies bool, rule engine.Rule) ([]string, error) {
	matches, err := LoadMatches(ctx, l.Q, db.ListMatchesParams{StageID: stage.ID})
	if err != nil {
		return nil, err
	}
	if slices.ContainsFunc(matches, (*Match).inPlay) {
		return nil, problem.New(409, "stage-not-complete", "Des rencontres sont en cours.")
	}
	if err := l.Q.CancelChallenges(ctx, db.CancelChallengesParams{StageID: stage.ID}); err != nil || !qualifies {
		return nil, err
	}
	ladder, err := loadLadder(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return nil, err
	}
	ladder.Close()
	return ladder.Qualifiers(rule, l.now, ladder.joined, ladder.withdrawn)
}

func (l *Locked) reopen(ctx context.Context, stage db.Stage) error {
	next, err := l.neighbour(ctx, stage, 1)
	if err != nil {
		return err
	}
	if next != nil {
		if next.State == "ready" {
			err = l.cancelGeneration(ctx, *next)
		} else if next.State != "pending" {
			err = problem.Conflict("downstream-started")
		}
		if err != nil {
			return err
		}
		if err := l.Q.DeleteStageEntries(ctx, next.ID); err != nil {
			return err
		}
		if err := l.Q.ReviveEntries(ctx, stage.ID); err != nil {
			return err
		}
		if err := l.Q.ReactivateStageEntries(ctx, stage.ID); err != nil {
			return err
		}
	}
	if err := l.Q.WithdrawGoneEntries(ctx, stage.ID); err != nil {
		return err
	}
	if err := l.Q.DeleteStandings(ctx, stage.ID); err != nil {
		return err
	}
	if err := l.setStageState(ctx, stage, "running"); err != nil {
		return err
	}
	if isLadder(stage) {
		if err := l.forfeitWithdrawn(ctx, stage); err != nil {
			return err
		}
		return l.replay(ctx, stage)
	}
	return l.refresh(ctx, stage)
}

// refresh enregistre ce que le moteur recalcule de l'état lu.
func (l *Locked) refresh(ctx context.Context, stage db.Stage) error {
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	return board.save(ctx, l.Q, l.now)
}

// ── Tours ───────────────────────────────────────────────────────────────────

func requireRounds(stage db.Stage) error {
	if stage.Type != string(engine.Swiss) && stage.Type != string(engine.FFAPoints) {
		return problem.Transition("Seuls un suisse et une étape FFA avancent par tours.")
	}
	return requireOpen(stage)
}

// NextRound génère le tour suivant et rend son numéro.
func (l *Locked) NextRound(ctx context.Context, stage db.Stage) (int, error) {
	if err := requireRounds(stage); err != nil {
		return 0, err
	}
	board, err := load(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return 0, err
	}
	created, err := board.engine.Generate()
	if err != nil {
		return 0, err
	}
	if err := board.save(ctx, l.Q, l.now); err != nil {
		return 0, err
	}
	return created[0].Round, l.Q.TouchStage(ctx, stage.ID)
}

// CancelRound retire le dernier tour, s'il n'a pas commencé.
func (l *Locked) CancelRound(ctx context.Context, stage db.Stage, round int) error {
	if err := requireRounds(stage); err != nil {
		return err
	}
	matches, err := LoadMatches(ctx, l.Q, db.ListMatchesParams{StageID: stage.ID})
	if err != nil {
		return err
	}
	last := 0
	for _, m := range matches {
		last = max(last, m.Round)
	}
	switch {
	case round > last:
		return problem.NotFound()
	case round < last:
		return problem.Transition("Seul le dernier tour s'annule.")
	case round == 1:
		return problem.Transition("Le premier tour s'annule avec la génération de l'étape.")
	}
	started, err := l.startedMatches(ctx, stage, slices.DeleteFunc(matches, func(m *Match) bool { return m.Round != round }))
	if err != nil {
		return err
	}
	if started {
		return problem.Transition("Une rencontre de ce tour a commencé.")
	}
	if err := l.Q.DeleteRound(ctx, db.DeleteRoundParams{StageID: stage.ID, Round: round}); err != nil {
		return err
	}
	// Les statuts dépendent du dernier tour.
	if err := l.refresh(ctx, stage); err != nil {
		return err
	}
	return l.Q.TouchStage(ctx, stage.ID)
}

// StageView est la forme publique d'une étape : sa configuration est rendue avec ses valeurs par défaut.
type StageView struct {
	ID            uuid.UUID       `json:"id"`
	TournamentID  uuid.UUID       `json:"tournament_id"`
	Position      int             `json:"position"`
	Name          string          `json:"name"`
	Type          string          `json:"type"`
	Config        engine.Config   `json:"config"`
	Qualification json.RawMessage `json:"qualification"`
	State         string          `json:"state"`
	Version       int             `json:"version"`
}

func ViewStage(stage db.Stage, entries int, ruleset Ruleset) (StageView, error) {
	config, err := engine.ParseConfig(engine.StageType(stage.Type), stage.Config, ruleset.engine())
	if err != nil {
		return StageView{}, err
	}
	if swiss, ok := config.(*engine.SwissConfig); ok && swiss.Rounds == nil && swiss.WinsToAdvance == nil && stage.State != "pending" {
		// L'effectif fixe le nombre de tours à la génération.
		swiss.Rounds = ptr(engine.DefaultSwissRounds(max(2, entries)))
	}
	return StageView{
		ID: stage.ID, TournamentID: stage.TournamentID, Position: stage.Position, Name: stage.Name, Type: stage.Type,
		Config: config, Qualification: stage.Qualification, State: stage.State, Version: stage.Version,
	}, nil
}
