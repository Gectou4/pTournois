package competition

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

func isLadder(stage db.Stage) bool { return stage.Type == string(engine.LadderStage) }

func ladderConfig(stage db.Stage, ruleset Ruleset) (*engine.LadderConfig, error) {
	config, err := engine.ParseConfig(engine.LadderStage, stage.Config, ruleset.engine())
	if err != nil {
		return nil, err
	}
	return config.(*engine.LadderConfig), nil
}

// openLadder prépare le groupe et les cotes de départ : les rencontres viendront des défis.
func (l *Locked) openLadder(ctx context.Context, stage db.Stage) error {
	config, err := ladderConfig(stage, l.Rules)
	if err != nil {
		return err
	}
	if err := l.Q.CreateGroup(ctx, db.CreateGroupParams{ID: db.NewID(), StageID: stage.ID, Kind: string(engine.KindLadder), Number: 1}); err != nil {
		return err
	}
	return l.Q.OpenRatings(ctx, db.OpenRatingsParams{StageID: stage.ID, Rating: config.InitialRating})
}

func (l *Locked) joinLadder(ctx context.Context, stage db.Stage, entry uuid.UUID) error {
	config, err := ladderConfig(stage, l.Rules)
	if err != nil {
		return err
	}
	if err := l.Q.JoinStage(ctx, db.JoinStageParams{StageID: stage.ID, EntryID: entry, TournamentID: l.ID}); err != nil {
		return err
	}
	return l.Q.CreateRating(ctx, db.CreateRatingParams{StageID: stage.ID, EntryID: entry, Rating: config.InitialRating})
}

// runningLadder rend le ladder en cours, ouvert aux inscriptions ; nil s'il n'y en a pas.
func (l *Locked) runningLadder(ctx context.Context) (*db.Stage, error) {
	if l.State != "in_progress" {
		return nil, nil
	}
	stage, err := l.Q.OpenLadder(ctx, l.ID)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, nil
	}
	return &stage, err
}

// createDuel crée la rencontre d'un défi accepté.
func (l *Locked) createDuel(ctx context.Context, c db.Challenge) (uuid.UUID, error) {
	groups, err := l.Q.ListGroups(ctx, c.StageID)
	if err != nil {
		return uuid.Nil, err
	}
	if len(groups) == 0 {
		return uuid.Nil, errors.New("ladder sans groupe")
	}
	last, err := l.Q.LastMatchNumbers(ctx, c.StageID)
	if err != nil {
		return uuid.Nil, err
	}
	match := db.CreateMatchesParams{
		ID: db.NewID(), StageID: c.StageID, GroupID: groups[0].ID, Key: fmt.Sprintf("D-M%d", last.Position+1), Round: 1, Position: last.Position + 1,
		BestOf: l.Rules.BestOf, State: "ready", ScheduledAt: &c.ProposedFor,
	}
	if _, err := l.Q.CreateMatches(ctx, []db.CreateMatchesParams{match}); err != nil {
		return uuid.Nil, err
	}
	slot := db.CreateSlotsParams{MatchID: match.ID, StageID: c.StageID, SourceType: string(engine.FromEntry)}
	a, b := slot, slot
	a.Number, a.EntryID = 1, &c.ChallengerEntryID
	b.Number, b.EntryID = 2, &c.ChallengedEntryID
	_, err = l.Q.CreateSlots(ctx, []db.CreateSlotsParams{a, b})
	return match.ID, err
}

func (l *Locked) scoreDuel(m *Match, result engine.Result) (engine.Score, error) {
	if m.State == "pending" || m.State == "cancelled" {
		return engine.Score{}, engine.ErrMatchNotReady
	}
	return engine.ScoreOf(l.Rules.engine(), m.BestOf, result, true)
}

// recordDuel enregistre une issue. La première fixe la position de la rencontre dans le rejeu des cotes.
func (l *Locked) recordDuel(ctx context.Context, m *Match, result engine.Result, at time.Time, automatic bool) error {
	score, err := l.scoreDuel(m, result)
	if err != nil {
		return err
	}
	row := db.UpdateMatchParams{
		ID: m.ID, State: "completed", Outcome: ptr(string(score.Outcome)), StartedAt: m.StartedAt, CompletedAt: m.CompletedAt, ValidationNo: m.ValidationNo,
	}
	if m.State != "completed" {
		row.CompletedAt = &at
	}
	if row.ValidationNo == nil {
		last, err := l.Q.LastMatchNumbers(ctx, m.StageID)
		if err != nil {
			return err
		}
		row.ValidationNo = ptr(last.ValidationNo + 1)
	}
	if err := l.Q.UpdateMatch(ctx, row); err != nil {
		return err
	}
	for i, slot := range m.Slots {
		forfeited := slices.Contains(result.Forfeits, slot.Number)
		issue := "loss"
		if score.Winner == i {
			issue = "win"
		} else if score.Winner < 0 && score.Outcome != engine.DoubleForfeit {
			issue = "draw"
		}
		if err := l.Q.UpdateSlot(ctx, db.UpdateSlotParams{
			MatchID: m.ID, Number: slot.Number, EntryID: slot.EntryID, Score: &score.Score[i], Result: &issue,
			Forfeited: forfeited, AutoForfeit: forfeited && automatic,
		}); err != nil {
			return err
		}
	}
	return nil
}

// clearMatch rend une rencontre à l'état donné, sans résultat ni score proposé.
func (l *Locked) clearMatch(ctx context.Context, m *Match, state string) error {
	if err := l.Q.UpdateMatch(ctx, db.UpdateMatchParams{ID: m.ID, State: state, ValidationNo: m.ValidationNo}); err != nil {
		return err
	}
	if err := l.Q.ClearSlots(ctx, m.ID); err != nil {
		return err
	}
	return clearResult(ctx, l.Q, m.ID)
}

// forfeitWithdrawn donne perdues les rencontres ouvertes des participants retirés.
func (l *Locked) forfeitWithdrawn(ctx context.Context, stage db.Stage) error {
	entries, err := l.Q.ListStageEntries(ctx, stage.ID)
	if err != nil {
		return err
	}
	gone := map[uuid.UUID]bool{}
	for _, entry := range entries {
		gone[entry.EntryID] = entry.Status == string(engine.Withdrawn)
	}
	matches, err := LoadMatches(ctx, l.Q, db.ListMatchesParams{StageID: stage.ID})
	if err != nil {
		return err
	}
	for _, m := range matches {
		if m.State != "ready" && !m.inPlay() {
			continue
		}
		var lost []int
		for _, slot := range m.Slots {
			if slot.EntryID != nil && gone[*slot.EntryID] {
				lost = append(lost, slot.Number)
			}
		}
		if lost != nil {
			if err := l.recordDuel(ctx, m, engine.Result{Forfeits: lost}, l.now, true); err != nil {
				return err
			}
		}
	}
	return nil
}

// ladder est l'état calculé d'un ladder.
type ladder struct {
	*engine.Ladder
	joined    map[string]time.Time
	withdrawn map[string]bool
}

func loadLadder(ctx context.Context, q *db.Queries, stage db.Stage, ruleset Ruleset) (*ladder, error) {
	rows, err := q.ListRatings(ctx, stage.ID)
	if err != nil {
		return nil, err
	}
	l := &ladder{joined: map[string]time.Time{}, withdrawn: map[string]bool{}}
	initial := map[string]int{}
	var entries []string
	for _, row := range rows {
		entry := row.EntryID.String()
		entries = append(entries, entry)
		initial[entry], l.joined[entry] = row.InitialRating, row.JoinedAt
		l.withdrawn[entry] = row.Status == string(engine.Withdrawn)
	}
	if l.Ladder, err = engine.NewLadder(stage.Config, entries, ruleset.engine(), initial); err != nil {
		return nil, err
	}
	matches, err := LoadMatches(ctx, q, db.ListMatchesParams{StageID: stage.ID, State: ptr("completed")})
	if err != nil {
		return nil, err
	}
	// Une rencontre sans `rated` vient d'un historique importé : elle ne compte pas.
	matches = slices.DeleteFunc(matches, func(m *Match) bool { return !m.Rated || m.ValidationNo == nil })
	slices.SortFunc(matches, func(a, b *Match) int { return cmp.Compare(*a.ValidationNo, *b.ValidationNo) })
	for _, m := range matches {
		result, ok := m.result()
		if !ok {
			for _, slot := range m.Slots {
				if slot.Forfeited {
					result.Forfeits = append(result.Forfeits, slot.Number)
				}
			}
		}
		if err := l.Record(m.Key, &engine.Duel{
			A: m.Slots[0].EntryID.String(), B: m.Slots[1].EntryID.String(), Result: result, CompletedAt: *m.CompletedAt,
		}); err != nil {
			return nil, fmt.Errorf("rejeu de %s : %w", m.Key, err)
		}
	}
	return l, nil
}

// replay recalcule toutes les cotes depuis le début (formats/ladder.md).
func (l *Locked) replay(ctx context.Context, stage db.Stage) error {
	ladder, err := loadLadder(ctx, l.Q, stage, l.Rules)
	if err != nil {
		return err
	}
	rows, err := ladder.Ratings()
	if err != nil {
		return err
	}
	for entry, row := range rows {
		update := db.UpdateRatingParams{
			StageID: stage.ID, EntryID: uuid.MustParse(entry), Rating: row.Rating, Wins: row.Wins, Draws: row.Draws, Losses: row.Losses,
		}
		if !row.LastPlayedAt.IsZero() {
			update.LastPlayedAt = &row.LastPlayedAt
		}
		if err := l.Q.UpdateRating(ctx, update); err != nil {
			return err
		}
	}
	return nil
}

// ── Défis ───────────────────────────────────────────────────────────────────

type ChallengeInput struct {
	ChallengedEntryID uuid.UUID `json:"challenged_entry_id"`
	ProposedFor       time.Time `json:"proposed_for"`
	Message           string    `json:"message"`
}

func (l *Locked) ladderStage(ctx context.Context, id uuid.UUID) (db.Stage, error) {
	stage, err := l.Stage(ctx, id)
	if err == nil && !isLadder(stage) {
		return stage, problem.Transition("Cette étape n'est pas un ladder.")
	}
	return stage, err
}

func (l *Locked) requireFuture(at time.Time) error {
	if !at.After(l.now) {
		return problem.At("/proposed_for", "La date doit être à venir.")
	}
	return nil
}

// Challenge propose une rencontre au nom de l'un des participants de l'auteur.
func (l *Locked) Challenge(ctx context.Context, stageID uuid.UUID, input ChallengeInput) (uuid.UUID, error) {
	stage, err := l.ladderStage(ctx, stageID)
	if err != nil {
		return uuid.Nil, err
	}
	challenger, err := l.challenger(ctx, stageID, input.ChallengedEntryID)
	if err != nil {
		return uuid.Nil, err
	}
	if err := errors.Join(l.RequireRunning(), requireOpen(stage)); err != nil {
		return uuid.Nil, err
	}
	entries, err := l.Q.ListStageEntries(ctx, stageID)
	if err != nil {
		return uuid.Nil, err
	}
	if !slices.ContainsFunc(entries, func(e db.ListStageEntriesRow) bool {
		return e.EntryID == input.ChallengedEntryID && e.Status == string(engine.Active)
	}) {
		return uuid.Nil, problem.At("/challenged_entry_id", "Ce participant ne joue pas dans ce ladder.")
	}
	if err := l.requireFuture(input.ProposedFor); err != nil {
		return uuid.Nil, err
	}
	config, err := ladderConfig(stage, l.Rules)
	if err != nil {
		return uuid.Nil, err
	}
	if err := l.checkLimits(ctx, stageID, challenger, input.ChallengedEntryID, config); err != nil {
		return uuid.Nil, err
	}
	id := db.NewID()
	return id, l.Q.CreateChallenge(ctx, db.CreateChallengeParams{
		ID: id, StageID: stageID, ChallengerEntryID: challenger, ChallengedEntryID: input.ChallengedEntryID,
		ProposedFor: input.ProposedFor, Message: input.Message, ExpiresAt: l.expiry(config),
	})
}

func (l *Locked) expiry(config *engine.LadderConfig) *time.Time {
	if config.ChallengeExpiryHour == nil {
		return nil
	}
	return ptr(l.now.Add(time.Duration(*config.ChallengeExpiryHour) * time.Hour))
}

func (l *Locked) challenger(ctx context.Context, stage, challenged uuid.UUID) (uuid.UUID, error) {
	if l.me.Player == nil {
		return uuid.Nil, problem.Forbidden()
	}
	entries, err := l.Q.ActiveEntriesOfPlayer(ctx, db.ActiveEntriesOfPlayerParams{StageID: stage, PlayerID: *l.me.Player})
	if err != nil {
		return uuid.Nil, err
	}
	for _, entry := range entries {
		if entry.ID == challenged {
			continue
		}
		if mine, err := Controls(ctx, l.Q, l.me, entry); err != nil || mine {
			return entry.ID, err
		}
	}
	return uuid.Nil, problem.Forbidden()
}

func (l *Locked) checkLimits(ctx context.Context, stage, challenger, challenged uuid.UUID, config *engine.LadderConfig) error {
	open, err := l.Q.OpenBetween(ctx, db.OpenBetweenParams{StageID: stage, A: challenger, B: challenged})
	if err != nil {
		return err
	}
	if open {
		return problem.Conflict("challenge-already-open")
	}
	if config.MaxOpenChallenges != nil {
		for _, entry := range []uuid.UUID{challenger, challenged} {
			count, err := l.Q.CountOpenChallenges(ctx, db.CountOpenChallengesParams{StageID: stage, EntryID: entry})
			if err != nil {
				return err
			}
			if count >= *config.MaxOpenChallenges {
				return problem.Conflict("challenge-limit-reached")
			}
		}
	}
	if config.MaxRatingGap != nil {
		gap, err := l.Q.RatingGap(ctx, db.RatingGapParams{StageID: stage, A: challenger, B: challenged})
		if err != nil {
			return err
		}
		if gap > *config.MaxRatingGap {
			return problem.Conflict("rating-gap-too-large")
		}
	}
	if config.RematchCooldownHour != nil {
		recent, err := l.Q.PlayedSince(ctx, db.PlayedSinceParams{StageID: stage, Hours: *config.RematchCooldownHour, A: &challenger, B: &challenged})
		if err != nil {
			return err
		}
		if recent {
			return problem.Conflict("rematch-too-soon")
		}
	}
	return nil
}

type ChallengeAnswer struct {
	Action      string     `json:"action"`
	ProposedFor *time.Time `json:"proposed_for"`
	Message     *string    `json:"message"`
}

// Answer accepte, refuse, annule un défi, ou propose une autre date.
func (l *Locked) Answer(ctx context.Context, c db.Challenge, answer ChallengeAnswer) error {
	challenger, err := l.controls(ctx, c.ChallengerEntryID)
	if err != nil {
		return err
	}
	challenged, err := l.controls(ctx, c.ChallengedEntryID)
	if err != nil {
		return err
	}
	if !challenger && !challenged || answer.Action == "cancel" && !challenger {
		return problem.Forbidden()
	}
	if c.State != "proposed" {
		return problem.Conflict("invalid-transition")
	}
	if err := l.RequireRunning(); err != nil {
		return err
	}
	awaitsChallenger := c.AwaitingEntryID == c.ChallengerEntryID
	if answer.Action != "cancel" && !(awaitsChallenger && challenger || !awaitsChallenger && challenged) {
		return problem.Conflict("not-your-turn")
	}
	stage, err := l.ladderStage(ctx, c.StageID)
	if err != nil {
		return err
	}
	if answer.Message != nil {
		c.Message = *answer.Message
	}
	switch answer.Action {
	case "accept":
		if err := requireOpen(stage); err != nil {
			return err
		}
		match, err := l.createDuel(ctx, c)
		if err != nil {
			return err
		}
		c.State, c.MatchID = "accepted", &match
	case "counter":
		if answer.ProposedFor == nil {
			return problem.At("/proposed_for", "Date obligatoire pour une contre-proposition.")
		}
		if err := l.requireFuture(*answer.ProposedFor); err != nil {
			return err
		}
		config, err := ladderConfig(stage, l.Rules)
		if err != nil {
			return err
		}
		// L'autre camp dispose à son tour du délai de réponse complet.
		c.ProposedFor, c.ExpiresAt, c.AwaitingEntryID = *answer.ProposedFor, l.expiry(config), c.ChallengerEntryID
		if awaitsChallenger {
			c.AwaitingEntryID = c.ChallengedEntryID
		}
	case "cancel":
		c.State = "cancelled"
	default:
		c.State = "declined"
	}
	return l.Q.UpdateChallenge(ctx, db.UpdateChallengeParams{
		ID: c.ID, State: c.State, AwaitingEntryID: c.AwaitingEntryID, ProposedFor: c.ProposedFor, Message: c.Message, ExpiresAt: c.ExpiresAt, MatchID: c.MatchID,
	})
}

// ── Échéances ───────────────────────────────────────────────────────────────

// applyDeadlines confirme les scores restés sans réponse et ferme les défis expirés (domain.md, § 5.4).
func (l *Locked) applyDeadlines(ctx context.Context) error {
	reports, err := l.Q.ExpiredReports(ctx, l.ID)
	if err != nil {
		return err
	}
	for _, report := range reports {
		// Relue à chaque fois : la confirmation précédente a pu la modifier.
		match, err := LoadMatch(ctx, l.Q, report.StageID, report.ID)
		if err != nil {
			return err
		}
		if match.State != "reported" {
			continue
		}
		var games []GameInput
		if err := json.Unmarshal(report.Games, &games); err != nil {
			return fmt.Errorf("score proposé illisible : %w", err)
		}
		err = l.Record(ctx, match, played(games), games, report.Deadline)
		var refusal engine.Error
		if errors.As(err, &refusal) {
			// Score devenu impossible : un arbitre tranche.
			err = l.Q.SetMatchState(ctx, db.SetMatchStateParams{ID: match.ID, State: "disputed"})
		}
		if err != nil {
			return err
		}
	}
	return l.Q.ExpireChallenges(ctx, l.ID)
}
