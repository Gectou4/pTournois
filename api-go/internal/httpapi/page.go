package httpapi

import (
	"encoding/base64"
	"encoding/json"
	"time"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

type list[T any] struct {
	Items []T `json:"items"`
}

type page[T any] struct {
	Items      []T     `json:"items"`
	NextCursor *string `json:"next_cursor"`
}

// each applique une vue ; une liste vide reste une liste.
func each[Row, View any](rows []Row, view func(Row) View) []View {
	views := make([]View, len(rows))
	for i, row := range rows {
		views[i] = view(row)
	}
	return views
}

// paginate attend une ligne de trop s'il reste une page ; key donne la position d'une ligne.
func paginate[Row, View any](rows []Row, limit int, view func(Row) View, key func(Row) []string) page[View] {
	var next *string
	if len(rows) > limit {
		rows = rows[:limit]
		encoded, _ := json.Marshal(key(rows[limit-1])) // des textes : jamais d'erreur
		cursor := base64.RawURLEncoding.EncodeToString(encoded)
		next = &cursor
	}
	return page[View]{each(rows, view), next}
}

// after lit le curseur, une liste de size textes ; nil sans curseur.
func (c *call) after(size int) ([]string, error) {
	cursor := c.text("cursor")
	if cursor == nil {
		return nil, nil
	}
	content, err := base64.RawURLEncoding.DecodeString(*cursor)
	var values []string
	if err != nil || json.Unmarshal(content, &values) != nil || len(values) != size {
		return nil, badCursor()
	}
	return values, nil
}

func badCursor() error { return problem.At("/cursor", "Curseur illisible.") }

// afterName lit un curseur (texte de tri, identifiant).
func (c *call) afterName() (*string, *uuid.UUID, error) {
	values, err := c.after(2)
	if err != nil || values == nil {
		return nil, nil, err
	}
	id, err := uuid.Parse(values[1])
	if err != nil {
		return nil, nil, badCursor()
	}
	return &values[0], &id, nil
}

// afterDate lit un curseur (date de création, identifiant).
func (c *call) afterDate() (*time.Time, *uuid.UUID, error) {
	text, id, err := c.afterName()
	if err != nil || text == nil {
		return nil, nil, err
	}
	at, err := time.Parse(time.RFC3339Nano, *text)
	if err != nil {
		return nil, nil, badCursor()
	}
	return &at, id, nil
}

func dateKey(at time.Time, id uuid.UUID) []string {
	return []string{at.UTC().Format(time.RFC3339Nano), id.String()}
}

// optional distingue un champ absent d'un champ `null`.
type optional[T any] struct {
	given bool
	value T
}

func (o *optional[T]) UnmarshalJSON(content []byte) error {
	o.given = true
	return json.Unmarshal(content, &o.value)
}

// pointer rend nil si le champ est absent.
func (o *optional[T]) pointer() *T {
	if !o.given {
		return nil
	}
	return &o.value
}

func (o *optional[T]) apply(target *T) {
	if o.given {
		*target = o.value
	}
}
