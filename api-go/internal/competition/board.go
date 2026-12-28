package competition

import (
	"context"
	"fmt"
	"slices"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// board relie une étape enregistrée au moteur qui la calcule.
type board struct {
	stage   db.Stage
	engine  *engine.Stage
	matches map[string]*Match // tels que lus dans la base
	status  map[string]string
}

// load retrouve l'état du moteur sans rien régénérer : un arbre importé garde ses liens.
func load(ctx context.Context, q *db.Queries, stage db.Stage, ruleset Ruleset) (*board, error) {
	rows, err := q.ListStageEntries(ctx, stage.ID)
	if err != nil {
		return nil, err
	}
	b := &board{stage: stage, matches: map[string]*Match{}, status: map[string]string{}}
	snapshot := engine.Snapshot{Results: map[string]engine.Result{}, Withdrawn: map[string][]string{}}
	var entries []string
	for _, row := range rows {
		entry := row.EntryID.String()
		entries = append(entries, entry)
		b.status[entry] = row.Status
		if row.Status == string(engine.Withdrawn) {
			snapshot.Withdrawn[entry] = nil
		}
		if row.Pool != nil {
			for len(snapshot.Pools) < *row.Pool {
				snapshot.Pools = append(snapshot.Pools, nil)
			}
			snapshot.Pools[*row.Pool-1] = append(snapshot.Pools[*row.Pool-1], entry)
		}
	}
	if b.engine, err = engine.NewStage(engine.StageType(stage.Type), stage.Config, entries, ruleset.engine()); err != nil {
		return nil, err
	}
	matches, err := LoadMatches(ctx, q, db.ListMatchesParams{StageID: stage.ID})
	if err != nil || len(matches) == 0 {
		return b, err
	}
	for _, m := range matches {
		b.matches[m.Key] = m
		snapshot.Matches = append(snapshot.Matches, m.structure())
		if result, ok := m.result(); ok {
			snapshot.Results[m.Key] = result
		}
		for _, slot := range m.Slots {
			if slot.EntryID == nil || slot.AutoForfeit || m.State != "completed" && m.State != "cancelled" {
				continue
			}
			if keys, withdrawn := snapshot.Withdrawn[slot.EntryID.String()]; withdrawn {
				snapshot.Withdrawn[slot.EntryID.String()] = append(keys, m.Key)
			}
		}
	}
	if err := b.engine.Restore(snapshot); err != nil {
		return nil, fmt.Errorf("étape %s : %w", stage.ID, err)
	}
	return b, nil
}

// structure rend la rencontre sans résultat, avec l'origine de chaque place.
func (m *Match) structure() engine.Match {
	match := engine.Match{Key: m.Key, Kind: m.Kind, Group: m.GroupNumber, Round: m.Round, Position: m.Position, BestOf: m.BestOf}
	for _, s := range m.Slots {
		slot := engine.Slot{Source: engine.Source{Type: engine.SourceType(s.SourceType)}}
		if s.SourceSeed != nil {
			slot.Source.Seed = *s.SourceSeed
		}
		if s.SourceKey != nil {
			slot.Source.Match = *s.SourceKey
		}
		switch slot.Source.Type {
		case engine.FromEntry:
			slot.Entry = s.EntryID.String()
		case engine.FromEmpty:
			slot.Entry = engine.Empty
		}
		match.Slots = append(match.Slots, slot)
	}
	return match
}

// requireIdle refuse de modifier une rencontre dont dépend une autre déjà en cours.
func (b *board) requireIdle(keys ...string) error {
	for _, key := range keys {
		for _, dependent := range b.engine.Dependents(key) {
			if b.matches[dependent].inPlay() {
				return problem.Conflict("downstream-started")
			}
		}
	}
	return nil
}

// save écrit les seules différences entre le moteur et la base ; at date les rencontres qui se terminent.
func (b *board) save(ctx context.Context, q *db.Queries, at time.Time) error {
	groups, err := b.saveGroups(ctx, q)
	if err != nil {
		return err
	}
	matches := b.engine.Matches()
	keys := make(map[string]uuid.UUID, len(matches))
	var created []db.CreateMatchesParams
	for _, m := range matches {
		if old := b.matches[m.Key]; old != nil {
			keys[m.Key] = old.ID
			continue
		}
		keys[m.Key] = db.NewID()
		row := db.CreateMatchesParams{
			ID: keys[m.Key], StageID: b.stage.ID, GroupID: groups[GroupView{m.Kind, m.Group}], Key: m.Key, Round: m.Round, Position: m.Position,
			BestOf: m.BestOf, State: string(m.State), Outcome: orNil(string(m.Outcome)),
		}
		if m.State == engine.Completed {
			row.CompletedAt = &at
		}
		created = append(created, row)
	}
	var slots []db.CreateSlotsParams
	for _, m := range matches {
		places := b.places(m, keys)
		if old := b.matches[m.Key]; old != nil {
			if err := update(ctx, q, old, m, places, at); err != nil {
				return err
			}
			continue
		}
		for _, place := range places {
			place.StageID = b.stage.ID
			slots = append(slots, db.CreateSlotsParams(place))
		}
	}
	if len(created) > 0 {
		if _, err := q.CreateMatches(ctx, created); err != nil {
			return err
		}
		if _, err := q.CreateSlots(ctx, slots); err != nil {
			return err
		}
	}
	return b.saveStatuses(ctx, q)
}

func orNil(value string) *string {
	if value == "" {
		return nil
	}
	return &value
}

func (b *board) saveGroups(ctx context.Context, q *db.Queries) (map[GroupView]uuid.UUID, error) {
	rows, err := q.ListGroups(ctx, b.stage.ID)
	if err != nil {
		return nil, err
	}
	groups := map[GroupView]uuid.UUID{}
	for _, row := range rows {
		groups[GroupView{engine.GroupKind(row.Kind), row.Number}] = row.ID
	}
	for _, m := range b.engine.Matches() {
		group := GroupView{m.Kind, m.Group}
		if _, known := groups[group]; known {
			continue
		}
		groups[group] = db.NewID()
		if err := q.CreateGroup(ctx, db.CreateGroupParams{ID: groups[group], StageID: b.stage.ID, Kind: string(m.Kind), Number: m.Group}); err != nil {
			return nil, err
		}
	}
	if len(b.matches) > 0 {
		return groups, nil
	}
	// À la génération, chaque participant garde sa poule, même s'il n'y joue pas.
	for i, pool := range b.engine.Pools() {
		if err := q.SetPool(ctx, db.SetPoolParams{GroupID: groups[GroupView{engine.KindPool, i + 1}], StageID: b.stage.ID, Entries: ids(pool)}); err != nil {
			return nil, err
		}
	}
	return groups, nil
}

// places traduit les places du moteur en lignes de la base.
func (b *board) places(m engine.Match, keys map[string]uuid.UUID) []db.MatchSlot {
	done := m.State == engine.Completed
	result, _ := b.engine.Result(m.Key)
	places := make([]db.MatchSlot, len(m.Slots))
	for i, slot := range m.Slots {
		place := db.MatchSlot{MatchID: keys[m.Key], Number: i + 1, SourceType: string(slot.Source.Type), Rank: slot.Rank}
		if slot.Source.Seed != 0 {
			place.SourceSeed = ptr(slot.Source.Seed)
		}
		if slot.Source.Match != "" {
			place.SourceMatchID = ptr(keys[slot.Source.Match])
		}
		if slot.Entry != "" && slot.Entry != engine.Empty {
			place.EntryID = ptr(uuid.MustParse(slot.Entry))
			place.AutoForfeit = b.engine.AutoForfeit(slot.Entry, m.Key)
			if done {
				place.Result = outcome(m, slot.Entry)
			}
		}
		if done {
			place.Score = slot.Score
		}
		place.Forfeited = place.AutoForfeit || done && slices.Contains(result.Forfeits, i+1)
		places[i] = place
	}
	return places
}

func outcome(m engine.Match, entry string) *string {
	switch {
	case m.Kind == engine.KindFFA, m.Outcome == engine.Bye:
		return nil
	case m.Winner == entry:
		return ptr("win")
	case m.Winner == "":
		return ptr("draw")
	}
	return ptr("loss")
}

func update(ctx context.Context, q *db.Queries, old *Match, m engine.Match, places []db.MatchSlot, at time.Time) error {
	var changed []db.MatchSlot
	moved := false
	for i, place := range places {
		before := old.Slots[i].MatchSlot
		if !same(before.EntryID, place.EntryID) {
			moved = true
		}
		if !same(before.EntryID, place.EntryID) || !same(before.Score, place.Score) || !same(before.Result, place.Result) ||
			!same(before.Rank, place.Rank) || before.Forfeited != place.Forfeited || before.AutoForfeit != place.AutoForfeit {
			changed = append(changed, place)
		}
	}
	state := string(m.State)
	if m.State == engine.Ready && !moved && old.inPlay() {
		state = old.State // pour le moteur, une rencontre en cours est prête
	}
	if len(changed) == 0 && state == old.State && same(orNil(string(m.Outcome)), old.Outcome) {
		return nil
	}
	row := db.UpdateMatchParams{ID: old.ID, State: state, Outcome: orNil(string(m.Outcome)), StartedAt: old.StartedAt, ValidationNo: old.ValidationNo}
	if m.State == engine.Completed {
		row.CompletedAt = &at
		if old.State == "completed" {
			row.CompletedAt = old.CompletedAt
		}
	} else if state != old.State {
		row.StartedAt = nil
		if err := clearResult(ctx, q, old.ID); err != nil {
			return err
		}
	}
	if err := q.UpdateMatch(ctx, row); err != nil {
		return err
	}
	if moved {
		if err := q.DeleteVetoes(ctx, old.ID); err != nil {
			return err
		}
		if err := q.FreeSlots(ctx, old.ID); err != nil {
			return err
		}
		changed = places
	}
	for _, place := range changed {
		if err := q.UpdateSlot(ctx, db.UpdateSlotParams{
			MatchID: old.ID, Number: place.Number, EntryID: place.EntryID, Score: place.Score, Result: place.Result,
			Rank: place.Rank, Forfeited: place.Forfeited, AutoForfeit: place.AutoForfeit,
		}); err != nil {
			return err
		}
	}
	return nil
}

// clearResult efface les manches et les scores proposés.
func clearResult(ctx context.Context, q *db.Queries, match uuid.UUID) error {
	if err := q.DeleteGames(ctx, match); err != nil {
		return err
	}
	return q.DeleteReports(ctx, match)
}

func same[T comparable](a, b *T) bool { return a == b || a != nil && b != nil && *a == *b }

func (b *board) saveStatuses(ctx context.Context, q *db.Queries) error {
	for entry, status := range b.engine.Statuses() {
		if string(status) == b.status[entry] {
			continue
		}
		if err := q.SetStageEntryStatus(ctx, db.SetStageEntryStatusParams{StageID: b.stage.ID, EntryID: uuid.MustParse(entry), Status: string(status)}); err != nil {
			return err
		}
	}
	return nil
}
