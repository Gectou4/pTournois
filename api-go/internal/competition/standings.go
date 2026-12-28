package competition

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
)

// standingKind : chaque classement se range dans un groupe de l'étape, celui du winner bracket pour un arbre.
var standingKind = map[engine.StageType]engine.GroupKind{
	engine.RoundRobin: engine.KindPool, engine.SingleElimination: engine.KindWinners, engine.DoubleElimination: engine.KindWinners,
	engine.Swiss: engine.KindSwiss, engine.FFAPoints: engine.KindFFA, engine.LadderStage: engine.KindLadder,
}

// Stats réunit les statistiques d'une ligne ; celles d'un autre format sont absentes.
type Stats struct {
	Played    *int  `json:"played,omitempty"`
	Wins      *int  `json:"wins,omitempty"`
	Draws     *int  `json:"draws,omitempty"`
	Losses    *int  `json:"losses,omitempty"`
	Points    *int  `json:"points,omitempty"`
	GameDiff  *int  `json:"game_diff,omitempty"`
	ScoreDiff *int  `json:"score_diff,omitempty"`
	Buchholz  *int  `json:"buchholz,omitempty"`
	Rating    *int  `json:"rating,omitempty"`
	Inactive  *bool `json:"inactive,omitempty"`
}

type StandingRow struct {
	Rank      int            `json:"rank"`
	Entry     EntryRef       `json:"entry"`
	Status    string         `json:"status"`
	Placement *PlacementView `json:"placement,omitempty"`
	Stats
}

type PlacementView struct {
	From int `json:"from"`
	To   int `json:"to"`
}

type StandingGroup struct {
	Kind   engine.GroupKind `json:"kind"`
	Number int              `json:"number"`
	Rows   []StandingRow    `json:"rows"`
}

type StandingsView struct {
	Final  bool            `json:"final"`
	Groups []StandingGroup `json:"groups"`
}

// Standings rend le classement figé d'une étape close, ou le calcule.
func Standings(ctx context.Context, q *db.Queries, stage db.Stage, ruleset Ruleset, now time.Time) (StandingsView, error) {
	view := StandingsView{Final: stage.State == "completed", Groups: []StandingGroup{}}
	var err error
	if view.Final {
		view.Groups, err = storedStandings(ctx, q, stage)
	}
	if err == nil && len(view.Groups) == 0 && stage.State != "pending" {
		view.Groups, err = computeStandings(ctx, q, stage, ruleset, now)
	}
	if err != nil {
		return view, err
	}
	entries, err := q.ListStageEntries(ctx, stage.ID)
	if err != nil {
		return view, err
	}
	byID := map[uuid.UUID]db.ListStageEntriesRow{}
	for _, entry := range entries {
		byID[entry.EntryID] = entry
	}
	for _, group := range view.Groups {
		for i := range group.Rows {
			entry := byID[group.Rows[i].Entry.ID]
			group.Rows[i].Entry.DisplayName, group.Rows[i].Status = entry.DisplayName, entry.Status
		}
	}
	return view, nil
}

func computeStandings(ctx context.Context, q *db.Queries, stage db.Stage, ruleset Ruleset, now time.Time) ([]StandingGroup, error) {
	kind := standingKind[engine.StageType(stage.Type)]
	if isLadder(stage) {
		ladder, err := loadLadder(ctx, q, stage, ruleset)
		if err != nil {
			return nil, err
		}
		active, inactive, err := ladder.Standings(now, ladder.joined, ladder.withdrawn)
		if err != nil {
			return nil, err
		}
		// Les inactifs suivent, sans quitter le classement.
		rows := make([]StandingRow, 0, len(active)+len(inactive))
		for i, row := range append(active, inactive...) {
			rows = append(rows, StandingRow{Rank: i + 1, Entry: EntryRef{ID: uuid.MustParse(row.Entry)}, Stats: Stats{
				Played: ptr(row.Wins + row.Draws + row.Losses), Wins: &row.Wins, Draws: &row.Draws, Losses: &row.Losses,
				Rating: &row.Rating, Inactive: ptr(i >= len(active)),
			}})
		}
		return []StandingGroup{{kind, 1, rows}}, nil
	}
	board, err := load(ctx, q, stage, ruleset)
	if err != nil {
		return nil, err
	}
	var groups []StandingGroup
	for _, standing := range board.engine.Standings() {
		group := StandingGroup{kind, standing.Group, make([]StandingRow, 0, len(standing.Rows))}
		for _, row := range standing.Rows {
			group.Rows = append(group.Rows, standingRow(kind, row))
		}
		groups = append(groups, group)
	}
	return groups, nil
}

func standingRow(kind engine.GroupKind, row engine.Row) StandingRow {
	line := StandingRow{Rank: row.Rank, Entry: EntryRef{ID: uuid.MustParse(row.Entry)}}
	if row.Placement != nil {
		line.Placement = &PlacementView{row.Placement.From, row.Placement.To}
		return line
	}
	line.Played, line.Wins, line.Points = &row.Played, &row.Wins, &row.Points
	if kind == engine.KindFFA {
		return line
	}
	line.Draws, line.Losses, line.GameDiff, line.ScoreDiff = &row.Draws, &row.Losses, &row.GameDiff, &row.ScoreDiff
	if kind == engine.KindSwiss {
		line.Buchholz = &row.Buchholz
	}
	return line
}

func storedStandings(ctx context.Context, q *db.Queries, stage db.Stage) ([]StandingGroup, error) {
	rows, err := q.ListStandings(ctx, stage.ID)
	if err != nil {
		return nil, err
	}
	groups := []StandingGroup{}
	for _, row := range rows {
		if len(groups) == 0 || groups[len(groups)-1].Number != row.Number {
			groups = append(groups, StandingGroup{Kind: standingKind[engine.StageType(stage.Type)], Number: row.Number})
		}
		line := StandingRow{Rank: row.Rank, Entry: EntryRef{ID: row.EntryID}}
		if err := json.Unmarshal(row.Stats, &line.Stats); err != nil {
			return nil, fmt.Errorf("statistiques illisibles : %w", err)
		}
		if row.PlacementFrom != nil {
			line.Placement = &PlacementView{*row.PlacementFrom, *row.PlacementFrom}
			if row.PlacementTo != nil {
				line.Placement.To = *row.PlacementTo
			}
		}
		group := &groups[len(groups)-1]
		group.Rows = append(group.Rows, line)
	}
	return groups, nil
}

// storeStandings fige le classement à la clôture.
func (l *Locked) storeStandings(ctx context.Context, stage db.Stage) error {
	computed, err := computeStandings(ctx, l.Q, stage, l.Rules, l.now)
	if err != nil {
		return err
	}
	rows, err := l.Q.ListGroups(ctx, stage.ID)
	if err != nil {
		return err
	}
	groups := map[GroupView]uuid.UUID{}
	for _, row := range rows {
		groups[GroupView{engine.GroupKind(row.Kind), row.Number}] = row.ID
	}
	var lines []db.CreateStandingsParams
	for _, group := range computed {
		id, known := groups[GroupView{group.Kind, group.Number}]
		if !known {
			return errors.New("groupe de classement absent")
		}
		for _, row := range group.Rows {
			stats, err := json.Marshal(row.Stats)
			if err != nil {
				return err
			}
			line := db.CreateStandingsParams{StageID: stage.ID, GroupID: id, EntryID: row.Entry.ID, Rank: row.Rank, Stats: stats}
			if row.Placement != nil {
				line.PlacementFrom, line.PlacementTo = &row.Placement.From, &row.Placement.To
			}
			lines = append(lines, line)
		}
	}
	if err := l.Q.DeleteStandings(ctx, stage.ID); err != nil {
		return err
	}
	_, err = l.Q.CreateStandings(ctx, lines)
	return err
}
