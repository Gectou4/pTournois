package contract

import (
	"errors"
	"net/url"
	"os"
	"path/filepath"
	"testing"

	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

func load(t *testing.T) map[string]*Operation {
	t.Helper()
	path := os.Getenv("CONTRACT_PATH")
	if path == "" {
		path = filepath.Join("..", "..", "..", "contract", "openapi.yaml")
	}
	c, err := Load(path)
	if err != nil {
		t.Fatal(err)
	}
	operations := map[string]*Operation{}
	for _, operation := range c.Operations {
		operations[operation.ID] = operation
	}
	if len(operations) != 78 {
		t.Fatalf("%d opérations, 78 attendues", len(operations))
	}
	return operations
}

func TestBody(t *testing.T) {
	const id = "0190A000-0000-7000-8000-00000000000A"
	operations := load(t)
	for _, c := range []struct {
		name, operation, body string
		pointers              []string // vide : accepté
		want                  string
	}{
		{"valide", "login", `{"identifier":"a","password":"b"}`, nil, `{"identifier":"a","password":"b"}`},
		{"illisible", "login", `{`, []string{""}, ""},
		{"suite inattendue", "login", `{"identifier":"a","password":"b"} 1`, []string{""}, ""},
		{"UTF-8 invalide", "login", "{\"identifier\":\"\xff\",\"password\":\"b\"}", []string{""}, ""},
		{"caractère nul", "login", `{"identifier":"a\u0000","password":"b"}`, []string{"/identifier"}, ""},
		{"champs absents", "login", `{}`, []string{"/identifier", "/password"}, ""},
		{"champ inconnu", "login", `{"identifier":"a","password":"b","role":1}`, []string{"/role"}, ""},
		{"courriel", "requestPasswordReset", `{"email":"non"}`, []string{"/email"}, ""},
		{"UUID en minuscules", "vetoMap", `{"map_id":"` + id + `"}`, nil, `{"map_id":"0190a000-0000-7000-8000-00000000000a"}`},
		{"noms libres", "createPlayer", `{"handle":"a","game_accounts":{"steam_id":"` + id + `"}}`, nil, `{"game_accounts":{"steam_id":"` + id + `"},"handle":"a"}`},
		{"entier décimal", "setResult", `{"forfeits":[1.0,2e0]}`, nil, `{"forfeits":[1,2]}`},
		{"exposant démesuré", "setResult", `{"forfeits":[1e999999999]}`, nil, ""},
		{"date en UTC", "scheduleMatch", `{"scheduled_at":"2027-01-01T01:00:00+02:00"}`, nil, `{"scheduled_at":"2026-12-31T23:00:00Z"}`},
		{"date hors limites", "scheduleMatch", `{"scheduled_at":"0001-01-01T00:00:00+02:00"}`, []string{"/scheduled_at"}, ""},
		{"date effacée", "scheduleMatch", `{"scheduled_at":null}`, nil, `{"scheduled_at":null}`},
		{"étape : champ inconnu", "createStage", `{"name":"a","type":"swiss","x":1}`, []string{"/x"}, ""},
		{"étape : branche choisie par le type", "createStage", `{"name":"a","type":"swiss","config":{"rounds":0}}`, []string{"/config/rounds"}, ""},
		{"étape : réglages liés", "createStage", `{"name":"a","type":"swiss","config":{"wins_to_advance":3}}`, []string{"/config/losses_to_eliminate"}, ""},
		{"résultat sans forme", "setResult", `{}`, []string{""}, ""},
	} {
		t.Run(c.name, func(t *testing.T) {
			media := "application/json"
			operation := operations[c.operation]
			if operation.Method == "PATCH" {
				media = "application/merge-patch+json"
			}
			body, err := operation.Body(media+"; charset=utf-8", []byte(c.body))
			if c.pointers == nil {
				if err != nil || c.want != "" && string(body) != c.want {
					t.Fatalf("obtenu %s, %v", body, err)
				}
				return
			}
			var refused *problem.Error
			if !errors.As(err, &refused) || refused.Status != 422 || len(refused.Fields) != len(c.pointers) {
				t.Fatalf("obtenu %+v", err)
			}
			for i, field := range refused.Fields {
				if field.Pointer != c.pointers[i] {
					t.Errorf("pointeur %q, attendu %q", field.Pointer, c.pointers[i])
				}
			}
		})
	}
	if _, err := operations["login"].Body("text/plain", []byte(`{}`)); err == nil {
		t.Error("type de contenu accepté")
	}
}

func TestQuery(t *testing.T) {
	list := load(t)["listTournaments"]
	query, err := list.Query(url.Values{"q": {"a"}, "inconnu": {"b"}})
	if err != nil || query["limit"] != "50" || query["q"] != "a" || len(query) != 2 {
		t.Fatalf("obtenu %v, %v", query, err)
	}
	for name, value := range map[string]string{"limit": "0", "q": "", "state": "x", "game_id": "x", "cursor": "\x00"} {
		var refused *problem.Error
		if _, err := list.Query(url.Values{name: {value}}); !errors.As(err, &refused) || refused.Fields[0].Pointer != "/"+name {
			t.Errorf("%s=%q : %v", name, value, err)
		}
	}
}
