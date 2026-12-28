package competition

import (
	"context"
	"slices"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// Match est une rencontre enregistrée, avec ses places, ses manches et son choix de cartes.
type Match struct {
	db.Match
	Kind        engine.GroupKind
	GroupNumber int
	StageState  string
	Sort        string // clé de lecture dans l'étape, sert de curseur
	Slots       []Slot
	Games       []GameInput
	Vetoes      []db.MatchVeto
}

type Slot struct {
	db.MatchSlot
	SourceKey   *string
	DisplayName *string
}

// GameInput est une manche : une valeur par place, et si besoin la carte et les choix des joueurs.
type GameInput struct {
	Values    []*int       `json:"values"`
	MapID     *uuid.UUID   `json:"map_id,omitempty"`
	OptionIDs []*uuid.UUID `json:"option_ids,omitempty"`
}

// LoadMatches lit les rencontres d'une étape, avec leur contenu.
func LoadMatches(ctx context.Context, q *db.Queries, filter db.ListMatchesParams) ([]*Match, error) {
	rows, err := q.ListMatches(ctx, filter)
	if err != nil || len(rows) == 0 {
		return []*Match{}, err
	}
	matches := make([]*Match, len(rows))
	byID := make(map[uuid.UUID]*Match, len(rows))
	keys := make([]uuid.UUID, len(rows))
	for i, row := range rows {
		matches[i] = &Match{
			Match: row.Match, Kind: engine.GroupKind(row.GroupKind), GroupNumber: row.GroupNumber,
			StageState: row.StageState, Sort: row.Sort, Games: []GameInput{}, Vetoes: []db.MatchVeto{},
		}
		byID[row.Match.ID], keys[i] = matches[i], row.Match.ID
	}
	slots, err := q.SlotsOf(ctx, keys)
	if err != nil {
		return nil, err
	}
	for _, row := range slots {
		m := byID[row.MatchSlot.MatchID]
		m.Slots = append(m.Slots, Slot{row.MatchSlot, row.SourceKey, row.DisplayName})
	}
	games, err := q.GamesOf(ctx, keys)
	if err != nil {
		return nil, err
	}
	for _, row := range games {
		m := byID[row.MatchID]
		m.Games = append(m.Games, GameInput{MapID: row.MapID})
	}
	results, err := q.GameResultsOf(ctx, keys)
	if err != nil {
		return nil, err
	}
	for _, row := range results {
		// Les manches se numérotent sans trou depuis 1.
		game := &byID[row.MatchID].Games[row.GameNumber-1]
		game.Values = append(game.Values, row.Value)
		game.OptionIDs = append(game.OptionIDs, row.OptionID)
	}
	vetoes, err := q.VetoesOf(ctx, keys)
	if err != nil {
		return nil, err
	}
	for _, row := range vetoes {
		m := byID[row.MatchID]
		m.Vetoes = append(m.Vetoes, row)
	}
	return matches, nil
}

// LoadMatch lit une seule rencontre.
func LoadMatch(ctx context.Context, q *db.Queries, stage, id uuid.UUID) (*Match, error) {
	matches, err := LoadMatches(ctx, q, db.ListMatchesParams{StageID: stage, ID: &id})
	if err != nil {
		return nil, err
	}
	if len(matches) == 0 {
		return nil, problem.NotFound()
	}
	return matches[0], nil
}

func played(games []GameInput) engine.Result {
	result := engine.Result{Games: make([][]*int, len(games))}
	for i, game := range games {
		result.Games[i] = game.Values
	}
	return result
}

// result rend le résultat enregistré ; un bye ou un forfait dû à un retrait n'en est pas un.
func (m *Match) result() (engine.Result, bool) {
	if m.State != "completed" {
		return engine.Result{}, false
	}
	if *m.Outcome == string(engine.Played) {
		return played(m.Games), true
	}
	var forfeits []int
	for _, slot := range m.Slots {
		if slot.Forfeited && !slot.AutoForfeit {
			forfeits = append(forfeits, slot.Number)
		}
	}
	return engine.Result{Forfeits: forfeits}, len(forfeits) > 0
}

// inPlay : `live`, `reported` et `disputed`, que le moteur ne distingue pas de `ready`.
func (m *Match) inPlay() bool { return inPlay(m.State) }

func inPlay(state string) bool { return state == "live" || state == "reported" || state == "disputed" }

func (m *Match) started() bool {
	_, recorded := m.result()
	return m.inPlay() || recorded
}

func (m *Match) has(entry uuid.UUID, auto bool) bool {
	return slices.ContainsFunc(m.Slots, func(s Slot) bool {
		return s.EntryID != nil && *s.EntryID == entry && (!auto || s.AutoForfeit)
	})
}

func (m *Match) requireOpenStage() error {
	if m.StageState == "completed" {
		return problem.Conflict("stage-complete")
	}
	return nil
}

// MatchView est la forme publique d'une rencontre.
type MatchView struct {
	ID          uuid.UUID  `json:"id"`
	StageID     uuid.UUID  `json:"stage_id"`
	Key         string     `json:"key"`
	Group       GroupView  `json:"group"`
	Round       int        `json:"round"`
	Position    int        `json:"position"`
	BestOf      int        `json:"best_of"`
	State       string     `json:"state"`
	Outcome     *string    `json:"outcome"`
	Slots       []SlotView `json:"slots"`
	Games       []GameView `json:"games"`
	Vetoes      []VetoView `json:"vetoes"`
	ScheduledAt *time.Time `json:"scheduled_at"`
	CompletedAt *time.Time `json:"completed_at"`
	Version     int        `json:"version"`
}

type GroupView struct {
	Kind   engine.GroupKind `json:"kind"`
	Number int              `json:"number"`
}

type SlotView struct {
	Number    int        `json:"number"`
	Source    SourceView `json:"source"`
	Entry     *EntryRef  `json:"entry"`
	Score     *int       `json:"score"`
	Result    *string    `json:"result"`
	Rank      *int       `json:"rank"`
	Forfeited bool       `json:"forfeited"`
}

type SourceView struct {
	Type     string     `json:"type"`
	Seed     *int       `json:"seed,omitempty"`
	MatchID  *uuid.UUID `json:"match_id,omitempty"`
	MatchKey *string    `json:"match_key,omitempty"`
}

type EntryRef struct {
	ID          uuid.UUID `json:"id"`
	DisplayName string    `json:"display_name"`
}

type GameView struct {
	Number    int          `json:"number"`
	Values    []*int       `json:"values"`
	MapID     *uuid.UUID   `json:"map_id"`
	OptionIDs []*uuid.UUID `json:"option_ids,omitempty"`
}

type VetoView struct {
	Step   int       `json:"step"`
	Slot   *int      `json:"slot"`
	Action string    `json:"action"`
	MapID  uuid.UUID `json:"map_id"`
}

func (m *Match) View() MatchView {
	v := MatchView{
		ID: m.ID, StageID: m.StageID, Key: m.Key, Group: GroupView{m.Kind, m.GroupNumber}, Round: m.Round, Position: m.Position,
		BestOf: m.BestOf, State: m.State, Outcome: m.Outcome, Slots: []SlotView{}, Games: []GameView{}, Vetoes: []VetoView{},
		ScheduledAt: utc(m.ScheduledAt), CompletedAt: utc(m.CompletedAt), Version: m.Version,
	}
	for _, s := range m.Slots {
		slot := SlotView{
			Number: s.Number, Source: SourceView{s.SourceType, s.SourceSeed, s.SourceMatchID, s.SourceKey},
			Score: s.Score, Result: s.Result, Rank: s.Rank, Forfeited: s.Forfeited,
		}
		if s.EntryID != nil {
			slot.Entry = &EntryRef{*s.EntryID, *s.DisplayName}
		}
		v.Slots = append(v.Slots, slot)
	}
	for i, g := range m.Games {
		game := GameView{Number: i + 1, Values: g.Values, MapID: g.MapID}
		if slices.ContainsFunc(g.OptionIDs, func(id *uuid.UUID) bool { return id != nil }) {
			game.OptionIDs = g.OptionIDs
		}
		v.Games = append(v.Games, game)
	}
	for _, s := range m.Vetoes {
		v.Vetoes = append(v.Vetoes, VetoView{s.Step, s.Slot, s.Action, s.MapID})
	}
	return v
}

func utc(t *time.Time) *time.Time {
	if t == nil {
		return nil
	}
	return ptr(t.UTC())
}
