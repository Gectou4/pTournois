// Package vectortest joue les vecteurs du contrat contre le moteur, en mémoire ou à travers la base.
package vectortest

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/Gectou4/pTournois/api-go/internal/engine"
)

// ExpectedFiles : un vecteur oublié ne doit pas passer inaperçu.
const ExpectedFiles = 123

type Scenario struct {
	Name      string           `json:"name"`
	StageType engine.StageType `json:"stage_type"`
	Ruleset   engine.Ruleset   `json:"ruleset"`
	Config    json.RawMessage  `json:"config"`
	Entries   []string         `json:"entries"`
	Steps     []Step           `json:"steps"`
}

type Step struct {
	Op     string `json:"op"`
	Match  string `json:"match"`
	Entry  string `json:"entry"`
	Result struct {
		Games   [][]*int `json:"games"`
		Forfeit []int    `json:"forfeit"`
	} `json:"result"`
	Rule        engine.Rule    `json:"rule"`
	Entries     []string       `json:"entries"`
	CompletedAt time.Time      `json:"completed_at"`
	Cancelled   bool           `json:"cancelled"`
	AsOf        time.Time      `json:"as_of"`
	JoinedAt    time.Time      `json:"joined_at"`
	Expect      map[string]any `json:"expect"`
}

func (s Step) EngineResult() engine.Result {
	return engine.Result{Games: s.Result.Games, Forfeits: s.Result.Forfeit}
}

// Dir est le dossier des vecteurs, vu d'un paquet de internal.
func Dir() string {
	if dir := os.Getenv("VECTORS_DIR"); dir != "" {
		return dir
	}
	return filepath.Join("..", "..", "..", "contract", "vectors")
}

func Files(t *testing.T) []string {
	t.Helper()
	files, err := filepath.Glob(filepath.Join(Dir(), "*", "*.json"))
	if err != nil {
		t.Fatal(err)
	}
	return files
}

func Read(t *testing.T, path string, into any) {
	t.Helper()
	content, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(content, into); err != nil {
		t.Fatalf("%s : %v", path, err)
	}
}

// Rename remplace chaque participant par le nom donné.
func (s Scenario) Rename(t *testing.T, names map[string]string) Scenario {
	t.Helper()
	encoded := text(s)
	pairs := make([]string, 0, 2*len(names))
	for old, name := range names {
		pairs = append(pairs, text(old), text(name))
	}
	var renamed Scenario
	if err := json.Unmarshal([]byte(strings.NewReplacer(pairs...).Replace(encoded)), &renamed); err != nil {
		t.Fatal(err)
	}
	return renamed
}

// Scenarios donne les vecteurs à étapes ; les tables de cas (sans `steps`) ont leurs propres tests.
func Scenarios(t *testing.T) []Scenario {
	t.Helper()
	var scenarios []Scenario
	for _, file := range Files(t) {
		var scenario Scenario
		Read(t, file, &scenario)
		if scenario.Steps != nil {
			scenarios = append(scenarios, scenario)
		}
	}
	if len(scenarios) == 0 {
		t.Fatalf("aucun vecteur dans %s", Dir())
	}
	return scenarios
}

// Reload rend l'étape relue après une opération.
type Reload func(*testing.T, Step, *engine.Stage) *engine.Stage

// Play joue un scénario et compare chaque réponse.
func Play(t *testing.T, scenario Scenario, reload Reload) {
	t.Helper()
	if scenario.StageType == engine.LadderStage {
		playLadder(t, scenario)
		return
	}
	var stage *engine.Stage
	for i, step := range scenario.Steps {
		var got map[string]any
		var err error
		if stage == nil {
			stage, err = engine.NewStage(scenario.StageType, scenario.Config, scenario.Entries, scenario.Ruleset)
		}
		if err == nil {
			got, err = stageStep(stage, step)
		}
		Compare(t, i, step, got, err)
		if reload != nil && stage != nil {
			before := Describe(stage.Matches())
			stage = reload(t, step, stage)
			if after := Describe(stage.Matches()); !reflect.DeepEqual(before, after) {
				t.Fatalf("étape %d (%s), après relecture :\navant %s\naprès %s", i, step.Op, text(before), text(after))
			}
		}
	}
}

func stageStep(stage *engine.Stage, step Step) (map[string]any, error) {
	matches := func(changed []engine.Match, err error) (map[string]any, error) {
		return map[string]any{"matches": Describe(changed)}, err
	}
	switch step.Op {
	case "generate":
		return matches(stage.Generate())
	case "record":
		return matches(stage.Record(step.Match, step.EngineResult()))
	case "withdraw":
		return matches(stage.Withdraw(step.Entry))
	case "is_complete":
		return map[string]any{"complete": stage.Complete()}, nil
	case "standings":
		return map[string]any{"groups": describeStandings(stage.Standings())}, nil
	case "qualifiers":
		entries, err := stage.Qualifiers(step.Rule)
		return map[string]any{"entries": append([]string{}, entries...)}, err
	}
	return nil, errors.New("opération inconnue : " + step.Op)
}

func playLadder(t *testing.T, scenario Scenario) {
	t.Helper()
	ladder, err := engine.NewLadder(scenario.Config, scenario.Entries, scenario.Ruleset, nil)
	if err != nil {
		t.Fatal(err)
	}
	for i, step := range scenario.Steps {
		got, err := LadderStep(ladder, scenario.Entries, step)
		Compare(t, i, step, got, err)
	}
}

// LadderStep joue une opération de ladder.
func LadderStep(ladder *engine.Ladder, entries []string, step Step) (map[string]any, error) {
	if step.Op == "record" {
		var duel *engine.Duel
		if !step.Cancelled {
			duel = &engine.Duel{A: step.Entries[0], B: step.Entries[1], Result: step.EngineResult(), CompletedAt: step.CompletedAt}
		}
		if err := ladder.Record(step.Match, duel); err != nil {
			return nil, err
		}
		rows, err := ladder.Ratings()
		ratings := map[string]int{}
		for entry, row := range rows {
			ratings[entry] = row.Rating
		}
		return map[string]any{"ratings": ratings}, err
	}
	joined := map[string]time.Time{}
	for _, entry := range entries {
		joined[entry] = step.JoinedAt
	}
	active, inactive, err := ladder.Standings(step.AsOf, joined, nil)
	rows, idle := []any{}, []string{}
	for _, row := range active {
		rows = append(rows, map[string]any{"rank": row.Rank, "entry": row.Entry, "rating": row.Rating, "wins": row.Wins, "draws": row.Draws, "losses": row.Losses})
	}
	for _, row := range inactive {
		idle = append(idle, row.Entry)
	}
	return map[string]any{"rows": rows, "inactive": idle}, err
}

// Compare vérifie la réponse à une opération, ou son refus.
func Compare(t *testing.T, i int, step Step, got map[string]any, err error) {
	t.Helper()
	if err != nil {
		var refusal engine.Error
		if !errors.As(err, &refusal) {
			t.Fatalf("étape %d (%s %s) : %v", i, step.Op, step.Match, err)
		}
		got = map[string]any{"error": string(refusal)}
	}
	if actual := normal(got); !reflect.DeepEqual(actual, normal(step.Expect)) {
		t.Fatalf("étape %d (%s %s)\nattendu %s\nobtenu  %s", i, step.Op, step.Match, text(step.Expect), text(actual))
	}
}

// normal ramène une valeur à ses types JSON, pour la comparer à un vecteur.
func normal(value any) any {
	var decoded any
	if err := json.Unmarshal([]byte(text(value)), &decoded); err != nil {
		panic(err)
	}
	return decoded
}

func text(value any) string {
	encoded, err := json.Marshal(value)
	if err != nil {
		panic(err)
	}
	return string(encoded)
}

// Describe rend des rencontres dans la forme des vecteurs.
func Describe(matches []engine.Match) []any {
	list := []any{}
	for _, m := range matches {
		var group any = string(m.Kind)
		switch m.Kind {
		case engine.KindPool, engine.KindSwiss:
			group = m.Group
		case engine.KindFFA:
			group = m.Position
		}
		slots := []any{}
		for _, slot := range m.Slots {
			source := map[string]any{"type": string(slot.Source.Type)}
			if slot.Source.Seed != 0 {
				source["seed"] = slot.Source.Seed
			}
			if slot.Source.Match != "" {
				source["match"] = slot.Source.Match
			}
			slots = append(slots, map[string]any{"source": source, "entry": orNull(slot.Entry), "score": slot.Score})
		}
		list = append(list, map[string]any{
			"key": m.Key, "group": group, "round": m.Round, "position": m.Position, "best_of": m.BestOf,
			"state": string(m.State), "outcome": orNull(string(m.Outcome)), "winner": orNull(m.Winner), "slots": slots,
		})
	}
	return list
}

func orNull(value string) any {
	if value == "" {
		return nil
	}
	return value
}

func describeStandings(standings []engine.Standing) []any {
	groups := []any{}
	for _, standing := range standings {
		rows := []any{}
		for _, row := range standing.Rows {
			line := map[string]any{"rank": row.Rank, "entry": row.Entry}
			switch {
			case row.Placement != nil:
				line["placement"] = map[string]any{"from": row.Placement.From, "to": row.Placement.To}
			case row.Round != 0:
				line["round"], line["heat_rank"], line["points"], line["wins"] = row.Round, row.HeatRank, row.Points, row.Wins
			default:
				line["played"], line["wins"], line["draws"], line["losses"] = row.Played, row.Wins, row.Draws, row.Losses
				line["points"], line["game_diff"], line["score_diff"] = row.Points, row.GameDiff, row.ScoreDiff
				if row.Status != "" {
					line["status"], line["buchholz"] = string(row.Status), row.Buchholz
				}
			}
			rows = append(rows, line)
		}
		groups = append(groups, map[string]any{"group": standing.Group, "rows": rows})
	}
	return groups
}

// Entries nomme n participants comme les vecteurs : e1, e2, etc.
func Entries(n int) []string {
	entries := make([]string, n)
	for i := range entries {
		entries[i] = "e" + strconv.Itoa(i+1)
	}
	return entries
}
