package engine_test

import (
	"os"
	"path/filepath"
	"slices"
	"testing"

	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/vectortest"
)

func TestVectorCount(t *testing.T) {
	if os.Getenv("VECTORS_DIR") != "" {
		t.Skip("autre jeu de vecteurs")
	}
	if n := len(vectortest.Files(t)); n != vectortest.ExpectedFiles {
		t.Fatalf("%d vecteurs trouvés, %d attendus", n, vectortest.ExpectedFiles)
	}
}

func TestVectors(t *testing.T) {
	for _, scenario := range vectortest.Scenarios(t) {
		t.Run(scenario.Name, func(t *testing.T) { vectortest.Play(t, scenario, nil) })
	}
}

func TestVectorsWithRestore(t *testing.T) {
	for _, scenario := range vectortest.Scenarios(t) {
		t.Run(scenario.Name, func(t *testing.T) {
			vectortest.Play(t, scenario, func(t *testing.T, _ vectortest.Step, stage *engine.Stage) *engine.Stage {
				restored, err := engine.NewStage(scenario.StageType, scenario.Config, scenario.Entries, scenario.Ruleset)
				if err == nil {
					err = restored.Restore(stage.Snapshot())
				}
				if err != nil {
					t.Fatal(err)
				}
				return restored
			})
		})
	}
}

func table[T any](t *testing.T, name string) []T {
	t.Helper()
	path := filepath.Join(vectortest.Dir(), filepath.FromSlash(name)+".json")
	if _, err := os.Stat(path); err != nil && os.Getenv("VECTORS_DIR") != "" {
		t.Skip("autre jeu de vecteurs")
	}
	var content struct {
		Cases []T `json:"cases"`
	}
	vectortest.Read(t, path, &content)
	if len(content.Cases) == 0 {
		t.Fatalf("%s est vide", name)
	}
	return content.Cases
}

func TestBracketOrder(t *testing.T) {
	type row struct {
		Size   int
		Expect []int
	}
	for _, c := range table[row](t, "seeding/bracket-order") {
		if got := engine.BracketOrder(c.Size); !slices.Equal(got, c.Expect) {
			t.Errorf("taille %d : %v, attendu %v", c.Size, got, c.Expect)
		}
	}
}

func TestSerpentine(t *testing.T) {
	type row struct {
		Entries, Groups int
		Expect          [][]int
	}
	for _, c := range table[row](t, "seeding/serpentine") {
		var seeds []int
		for seed := 1; seed <= c.Entries; seed++ {
			seeds = append(seeds, seed)
		}
		if got := engine.Serpentine(seeds, c.Groups); !slices.EqualFunc(got, c.Expect, slices.Equal) {
			t.Errorf("%d dans %d : %v, attendu %v", c.Entries, c.Groups, got, c.Expect)
		}
	}
}

func TestSeparateGroups(t *testing.T) {
	type row struct {
		Label  string
		Seeds  []engine.Qualified
		Expect []string
	}
	for _, c := range table[row](t, "seeding/avoid-same-group") {
		var got []string
		for _, seed := range engine.SeparateGroups(c.Seeds) {
			got = append(got, seed.Entry)
		}
		if !slices.Equal(got, c.Expect) {
			t.Errorf("%s : %v, attendu %v", c.Label, got, c.Expect)
		}
	}
	if got := engine.SeparateGroups([]engine.Qualified{{Group: 1, Rank: 1, Entry: "e1"}}); len(got) != 1 {
		t.Errorf("un seul qualifié : %v", got)
	}
}

func TestElo(t *testing.T) {
	type row struct {
		A      int `json:"rating_a"`
		B      int `json:"rating_b"`
		K      int `json:"k_factor"`
		Max    int `json:"max_diff"`
		Result string
		Expect int
	}
	halfPoints := map[string]int{"win": 2, "draw": 1, "loss": 0}
	for _, c := range table[row](t, "ladder/elo") {
		if got := engine.EloDelta(c.A, c.B, halfPoints[c.Result], c.K, c.Max); got != c.Expect {
			t.Errorf("%+v : %d", c, got)
		}
	}
}
