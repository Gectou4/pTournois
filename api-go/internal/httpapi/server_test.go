package httpapi

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Gectou4/pTournois/api-go/internal/contract"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// newServer échoue si une opération du contrat n'a pas de handler, ou l'inverse.
func newServer(t *testing.T) *Server {
	t.Helper()
	path := os.Getenv("CONTRACT_PATH")
	if path == "" {
		path = filepath.Join("..", "..", "..", "contract", "openapi.yaml")
	}
	doc, err := contract.Load(path)
	if err != nil {
		t.Fatal(err)
	}
	server, err := New(nil, nil, nil, doc, []string{"https://front.example"})
	if err != nil {
		t.Fatal(err)
	}
	return server
}

// TestRefusals couvre ce qui se décide avant toute lecture de la base.
func TestRefusals(t *testing.T) {
	server := newServer(t)
	const id = "/0190a000-0000-7000-8000-00000000000a"
	for _, c := range []struct {
		name, method, path string
		header             map[string]string
		status             int
		code               string
	}{
		{"chemin inconnu", "GET", "/v1/rien", nil, 404, "not-found"},
		{"racine", "GET", "/", nil, 404, "not-found"},
		{"barre finale", "GET", "/v1/me/", nil, 404, "not-found"},
		{"barre doublée", "GET", "/v1//me", nil, 404, "not-found"},
		{"méthode", "PUT", "/v1/me", nil, 405, "method-not-allowed"},
		{"identifiant mal formé", "GET", "/v1/players/12", nil, 404, "not-found"},
		{"identifiant sans tirets", "GET", "/v1/players/0190a00000007000800000000000000a", nil, 404, "not-found"},
		{"tour nul", "DELETE", "/v1/stages" + id + "/rounds/0", nil, 404, "not-found"},
		{"anonyme", "GET", "/v1/me", nil, 401, "unauthenticated"},
		{"identifiant avant connexion", "DELETE", "/v1/teams/x", nil, 404, "not-found"},
		{"autre site", "POST", "/v1/teams", map[string]string{"Origin": "https://ailleurs.example"}, 403, "origin-not-allowed"},
		{"site autorisé", "POST", "/v1/teams", map[string]string{"Origin": "https://front.example"}, 401, "unauthenticated"},
		{"même site", "POST", "/v1/teams", map[string]string{"Origin": "http://example.com"}, 401, "unauthenticated"},
		{"type de contenu", "POST", "/v1/auth/login", map[string]string{"Content-Type": "text/plain"}, 422, "validation-failed"},
	} {
		t.Run(c.name, func(t *testing.T) {
			request := httptest.NewRequest(c.method, c.path, strings.NewReader("{}"))
			for name, value := range c.header {
				request.Header.Set(name, value)
			}
			recorder := httptest.NewRecorder()
			server.ServeHTTP(recorder, request)
			var refusal problem.Error
			if err := json.Unmarshal(recorder.Body.Bytes(), &refusal); err != nil {
				t.Fatalf("%v : %s", err, recorder.Body)
			}
			if recorder.Code != c.status || refusal.Code != c.code || refusal.Status != c.status || refusal.Title == "" {
				t.Fatalf("obtenu %d %+v", recorder.Code, refusal)
			}
			if media := recorder.Header().Get("Content-Type"); media != "application/problem+json" {
				t.Errorf("type %q", media)
			}
			if c.status == http.StatusMethodNotAllowed && recorder.Header().Get("Allow") != "GET, HEAD, PATCH" {
				t.Errorf("Allow %q", recorder.Header().Get("Allow"))
			}
		})
	}
}

// TestCursor : un curseur rendu se relit ; un curseur inventé est refusé.
func TestCursor(t *testing.T) {
	rows := []string{"a", "é", "c"}
	view := func(s string) string { return s }
	first := paginate(rows, 2, view, func(s string) []string { return []string{s} })
	if len(first.Items) != 2 || first.NextCursor == nil {
		t.Fatalf("obtenu %+v", first)
	}
	c := &call{query: map[string]string{"cursor": *first.NextCursor}}
	if after, err := c.after(1); err != nil || after[0] != "é" {
		t.Fatalf("obtenu %v, %v", after, err)
	}
	if _, err := c.after(2); err == nil {
		t.Error("curseur d'une autre liste accepté")
	}
	if last := paginate(rows, 3, view, nil); last.NextCursor != nil {
		t.Error("curseur après la dernière page")
	}
}
