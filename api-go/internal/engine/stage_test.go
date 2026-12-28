package engine_test

import (
	"errors"
	"math/rand/v2"
	"reflect"
	"slices"
	"testing"

	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/vectortest"
)

var bo1 = engine.Ruleset{Decision: engine.ByGames, Unit: engine.UnitScore, BestOf: 1}

func newStage(t *testing.T, kind engine.StageType, config string, entries int) *engine.Stage {
	t.Helper()
	stage, err := engine.NewStage(kind, []byte(config), vectortest.Entries(entries), bo1)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := stage.Generate(); err != nil {
		t.Fatal(err)
	}
	return stage
}

func win(slot int) engine.Result {
	one, zero := 1, 0
	if slot == 1 {
		return engine.Result{Games: [][]*int{{&one, &zero}}}
	}
	return engine.Result{Games: [][]*int{{&zero, &one}}}
}

func record(t *testing.T, stage *engine.Stage, key string, slot int) {
	t.Helper()
	if _, err := stage.Record(key, win(slot)); err != nil {
		t.Fatalf("%s : %v", key, err)
	}
}

func refused(t *testing.T, err error, code engine.Error) {
	t.Helper()
	if !errors.Is(err, code) {
		t.Fatalf("erreur %v, attendu %s", err, code)
	}
}

func TestReopenStopsAtRecordedDependents(t *testing.T) {
	stage := newStage(t, engine.SingleElimination, `{}`, 4)
	record(t, stage, "W-R1-M1", 1)
	record(t, stage, "W-R1-M2", 1)
	record(t, stage, "W-R2-M1", 1)
	before := stage.Matches()
	_, err := stage.Reopen("W-R1-M1")
	refused(t, err, engine.ErrDownstreamStarted)
	if !reflect.DeepEqual(before, stage.Matches()) {
		t.Fatal("un refus a modifié l'étape")
	}
	if _, err := stage.Reopen("W-R2-M1"); err != nil {
		t.Fatal(err)
	}
	changed, err := stage.Reopen("W-R1-M1")
	if err != nil {
		t.Fatal(err)
	}
	if len(changed) != 2 || changed[0].State != engine.Ready || changed[1].State != engine.Pending {
		t.Fatalf("rencontres modifiées : %+v", changed)
	}
	if got := stage.Dependents("W-R1-M1"); !slices.Equal(got, []string{"W-R2-M1"}) {
		t.Fatalf("dépendantes : %v", got)
	}
}

func TestReinstateUndoesAWithdrawal(t *testing.T) {
	stage := newStage(t, engine.RoundRobin, `{}`, 4)
	record(t, stage, "G1-R1-M1", 1)
	before := stage.Matches()
	if _, err := stage.Withdraw("e1"); err != nil {
		t.Fatal(err)
	}
	if stage.Statuses()["e1"] != engine.Withdrawn {
		t.Fatal("e1 devrait être retiré")
	}
	if _, err := stage.Reinstate("e1"); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(before, stage.Matches()) {
		t.Fatal("la réintégration ne rend pas l'état d'avant le retrait")
	}
}

func TestReinstateRefusedOnceTheForfeitWasUsed(t *testing.T) {
	stage := newStage(t, engine.SingleElimination, `{}`, 4)
	if _, err := stage.Withdraw("e1"); err != nil {
		t.Fatal(err)
	}
	record(t, stage, "W-R1-M2", 1)
	record(t, stage, "W-R2-M1", 1)
	_, err := stage.Reinstate("e1")
	refused(t, err, engine.ErrDownstreamStarted)
}

func TestRestoreSortsAnImportedBracket(t *testing.T) {
	stage := newStage(t, engine.DoubleElimination, `{"grand_final":"reset"}`, 8)
	snapshot := stage.Snapshot()
	slices.Reverse(snapshot.Matches)
	restored, err := engine.NewStage(engine.DoubleElimination, []byte(`{"grand_final":"reset"}`), vectortest.Entries(8), bo1)
	if err != nil {
		t.Fatal(err)
	}
	if err := restored.Restore(snapshot); err != nil {
		t.Fatal(err)
	}
	byKey := func(a, b engine.Match) int { return slices.Compare([]byte(a.Key), []byte(b.Key)) }
	want, got := stage.Matches(), restored.Matches()
	slices.SortFunc(want, byKey)
	slices.SortFunc(got, byKey)
	if !reflect.DeepEqual(want, got) {
		t.Fatal("l'arbre relu diffère")
	}
}

func TestEliminationStatuses(t *testing.T) {
	stage := newStage(t, engine.DoubleElimination, `{}`, 4)
	record(t, stage, "W-R1-M1", 1)
	record(t, stage, "W-R1-M2", 1)
	if stage.Statuses()["e4"] != engine.Active {
		t.Fatal("e4 joue encore le loser bracket")
	}
	record(t, stage, "L-R1-M1", 1)
	if stage.Statuses()["e3"] != engine.Eliminated && stage.Statuses()["e4"] != engine.Eliminated {
		t.Fatal("le perdant du loser bracket devrait être éliminé")
	}
}

// Les vecteurs s'arrêtent à 64 participants : ici, aucune revanche n'est nécessaire et aucune n'est permise.
func TestLargeSwiss(t *testing.T) {
	for _, size := range []int{96, 151, 256} {
		stage := newStage(t, engine.Swiss, `{"rounds":12}`, size)
		rng := rand.New(rand.NewPCG(1, uint64(size)))
		met := map[[2]string]bool{}
		for round := 1; ; round++ {
			for _, m := range stage.Matches() {
				if m.Round != round || m.Outcome == engine.Bye {
					continue
				}
				a, b := m.Slots[0].Entry, m.Slots[1].Entry
				if pair := [2]string{min(a, b), max(a, b)}; met[pair] {
					t.Fatalf("%d participants, tour %d : revanche %v", size, round, pair)
				} else {
					met[pair] = true
				}
				record(t, stage, m.Key, 1+rng.IntN(2))
			}
			if stage.Complete() {
				break
			}
			if _, err := stage.Generate(); err != nil {
				t.Fatal(err)
			}
		}
	}
}

func TestInvalidConfigs(t *testing.T) {
	for name, c := range map[string]struct {
		kind   engine.StageType
		config string
	}{
		"un seul seuil":                   {engine.Swiss, `{"wins_to_advance":3}`},
		"seuils et série paire":           {engine.Swiss, `{"wins_to_advance":3,"losses_to_eliminate":3,"best_of":2}`},
		"critère inconnu en poules":       {engine.RoundRobin, `{"tie_breakers":["buchholz"]}`},
		"série paire en arbre":            {engine.SingleElimination, `{"best_of":2}`},
		"petite finale et arrêt":          {engine.SingleElimination, `{"third_place_match":true,"stop_at":2}`},
		"dernier tour qualificatif":       {engine.FFAPoints, `{"heat_size":4,"points_table":[1],"rounds":[{"advance_per_heat":2}]}`},
		"barème croissant":                {engine.FFAPoints, `{"heat_size":4,"points_table":[1,2],"rounds":[{}]}`},
		"tout le heat qualifié":           {engine.FFAPoints, `{"heat_size":4,"points_table":[1],"rounds":[{"advance_per_heat":4},{}]}`},
		"repêchés sur la dernière manche": {engine.FFAPoints, `{"heat_size":4,"points_table":[1],"rounds":[{"best_next":1}]}`},
	} {
		t.Run(name, func(t *testing.T) {
			_, err := engine.ParseConfig(c.kind, []byte(c.config), bo1)
			refused(t, err, engine.ErrInvalidConfig)
		})
	}
}
