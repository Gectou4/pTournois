package competition

import (
	"context"
	"encoding/json"
	"maps"
	"os"
	"testing"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/vectortest"
)

// TestVectorsInDatabase rejoue les vecteurs en enregistrant puis en relisant l'étape après chaque opération.
// Demande une base à jour dans TEST_DATABASE_URL ; chaque cas y est annulé à la fin.
func TestVectorsInDatabase(t *testing.T) {
	url := os.Getenv("TEST_DATABASE_URL")
	if url == "" {
		t.Skip("TEST_DATABASE_URL absent : voir scripts/conformance.sh")
	}
	pool, err := pgxpool.New(t.Context(), url)
	must(t, err)
	t.Cleanup(pool.Close)
	for _, scenario := range vectortest.Scenarios(t) {
		t.Run(scenario.Name, func(t *testing.T) {
			t.Parallel()
			tx, err := pool.Begin(t.Context())
			must(t, err)
			defer func() { _ = tx.Rollback(context.Background()) }()
			f := &fixture{tx: tx, q: db.New(tx)}
			scenario = f.prepare(t, scenario)
			if scenario.StageType == engine.LadderStage {
				f.playLadder(t, scenario)
				return
			}
			vectortest.Play(t, scenario, f.reload)
		})
	}
}

type fixture struct {
	tx      pgx.Tx
	q       *db.Queries
	stage   db.Stage
	ruleset Ruleset
	board   *board
}

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func (f *fixture) exec(t *testing.T, sql string, args ...any) {
	t.Helper()
	_, err := f.tx.Exec(t.Context(), sql, args...)
	must(t, err)
}

// prepare crée l'étape, et rend le scénario où chaque participant porte l'UUID de sa ligne.
func (f *fixture) prepare(t *testing.T, scenario vectortest.Scenario) vectortest.Scenario {
	t.Helper()
	ctx := t.Context()
	f.ruleset = Ruleset{Structure: "duel", BestOf: scenario.Ruleset.BestOf, Decision: scenario.Ruleset.Decision, ResultUnit: scenario.Ruleset.Unit}
	ruleset, err := json.Marshal(scenario.Ruleset)
	must(t, err)
	var game uuid.UUID
	must(t, f.tx.QueryRow(ctx, `SELECT id FROM games LIMIT 1`).Scan(&game))
	tournament, stage := db.NewID(), db.NewID()
	must(t, f.q.CreateTournament(ctx, db.CreateTournamentParams{
		ID: tournament, Slug: "vecteur-" + tournament.String(), Name: "Vecteur", GameID: game, Participation: "coop", Ruleset: ruleset, RegistrationMode: "open",
	}))
	must(t, f.q.CreateStage(ctx, db.CreateStageParams{
		ID: stage, TournamentID: tournament, Position: 1, Name: "Vecteur", Type: string(scenario.StageType), Config: scenario.Config,
	}))
	renamed := map[string]string{}
	var seeds []db.CreateStageEntriesParams
	for i, name := range scenario.Entries {
		id := db.NewID()
		renamed[name] = id.String()
		must(t, f.q.CreateEntry(ctx, db.CreateEntryParams{ID: id, TournamentID: tournament, Kind: "coop", DisplayName: name, State: "active"}))
		seeds = append(seeds, db.CreateStageEntriesParams{StageID: stage, EntryID: id, TournamentID: tournament, Seed: i + 1, Status: "active"})
	}
	_, err = f.q.CreateStageEntries(ctx, seeds)
	must(t, err)
	row, err := f.q.GetStage(ctx, stage)
	must(t, err)
	f.stage = row.Stage
	return scenario.Rename(t, renamed)
}

func (f *fixture) locked() *Locked {
	return &Locked{Tournament: &Tournament{Rules: f.ruleset}, Q: f.q}
}

func (f *fixture) match(t *testing.T, key string) *Match {
	t.Helper()
	matches, err := LoadMatches(t.Context(), f.q, db.ListMatchesParams{StageID: f.stage.ID})
	must(t, err)
	for _, m := range matches {
		if m.Key == key {
			return m
		}
	}
	return nil
}

func gamesOf(step vectortest.Step) []GameInput {
	var games []GameInput
	for _, values := range step.Result.Games {
		games = append(games, GameInput{Values: values})
	}
	return games
}

func (f *fixture) reload(t *testing.T, step vectortest.Step, stage *engine.Stage) *engine.Stage {
	t.Helper()
	ctx := t.Context()
	if f.board == nil {
		var err error
		f.board, err = load(ctx, f.q, f.stage, f.ruleset)
		must(t, err)
	}
	f.board.engine = stage
	must(t, f.board.save(ctx, f.q, step.CompletedAt))
	if _, refused := step.Expect["error"]; step.Op == "record" && !refused {
		must(t, f.locked().writeGames(ctx, f.match(t, step.Match).ID, gamesOf(step)))
	}
	f.exec(t, `SET CONSTRAINTS ALL IMMEDIATE`)
	var err error
	f.board, err = load(ctx, f.q, f.stage, f.ruleset)
	must(t, err)
	// Enregistrer sans rien changer ne doit rien écrire.
	before := f.versions(t)
	must(t, f.board.save(ctx, f.q, step.CompletedAt))
	if after := f.versions(t); !maps.Equal(before, after) {
		t.Fatalf("versions changées sans modification : %v, puis %v", before, after)
	}
	return f.board.engine
}

func (f *fixture) versions(t *testing.T) map[string]int {
	t.Helper()
	rows, err := f.tx.Query(t.Context(), `SELECT key, version FROM matches WHERE stage_id = $1`, f.stage.ID)
	must(t, err)
	return collect(t, rows)
}

// collect lit des lignes (texte, nombre).
func collect(t *testing.T, rows pgx.Rows) map[string]int {
	t.Helper()
	values := map[string]int{}
	var key string
	var value int
	_, err := pgx.ForEachRow(rows, []any{&key, &value}, func() error { values[key] = value; return nil })
	must(t, err)
	return values
}

func (f *fixture) playLadder(t *testing.T, scenario vectortest.Scenario) {
	t.Helper()
	ctx, l := t.Context(), f.locked()
	must(t, l.openLadder(ctx, f.stage))
	keys := map[string]string{}
	for i, step := range scenario.Steps {
		if step.Op == "standings" {
			ladder, err := loadLadder(ctx, f.q, f.stage, f.ruleset)
			must(t, err)
			got, err := vectortest.LadderStep(ladder.Ladder, scenario.Entries, step)
			vectortest.Compare(t, i, step, got, err)
			continue
		}
		if len(step.Entries) == 2 && step.Entries[0] == step.Entries[1] {
			continue // la base et l'API refusent déjà de créer cette rencontre
		}
		f.duel(t, l, keys, step)
		m := f.match(t, keys[step.Match])
		var err error
		if step.Cancelled {
			err = l.clearMatch(ctx, m, "cancelled")
		} else if err = l.recordDuel(ctx, m, step.EngineResult(), step.CompletedAt, false); err == nil {
			err = l.writeGames(ctx, m.ID, gamesOf(step))
		}
		if err != nil {
			vectortest.Compare(t, i, step, nil, err)
			continue
		}
		must(t, l.replay(ctx, f.stage))
		vectortest.Compare(t, i, step, map[string]any{"ratings": f.ratings(t)}, nil)
	}
}

// duel crée la rencontre. Un vecteur corrige aussi les participants, ce que l'API ne permet pas.
func (f *fixture) duel(t *testing.T, l *Locked, keys map[string]string, step vectortest.Step) {
	t.Helper()
	if keys[step.Match] == "" {
		entries := ids(step.Entries)
		id, err := l.createDuel(t.Context(), db.Challenge{
			StageID: f.stage.ID, ChallengerEntryID: entries[0], ChallengedEntryID: entries[1], ProposedFor: step.CompletedAt,
		})
		must(t, err)
		var key string
		must(t, f.tx.QueryRow(t.Context(), `SELECT key FROM matches WHERE id = $1`, id).Scan(&key))
		keys[step.Match] = key
		return
	}
	id := f.match(t, keys[step.Match]).ID
	if len(step.Entries) == 2 {
		f.exec(t, `UPDATE match_slots SET entry_id = NULL, source_type = 'seed', source_seed = number WHERE match_id = $1`, id)
		f.exec(t, `UPDATE match_slots SET source_type = 'entry', source_seed = NULL, entry_id = ($2::uuid[])[number] WHERE match_id = $1`, id, ids(step.Entries))
	}
}

func (f *fixture) ratings(t *testing.T) map[string]int {
	t.Helper()
	rows, err := f.tx.Query(t.Context(), `SELECT entry_id::text, rating FROM ladder_ratings WHERE stage_id = $1`, f.stage.ID)
	must(t, err)
	return collect(t, rows)
}
