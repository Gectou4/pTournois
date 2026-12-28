package contract

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"math"
	"regexp"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// decode lit du JSON. `1.0` et `1e2` y deviennent des entiers, comme le veut JSON Schema.
func decode(content []byte) (any, error) {
	unreadable := problem.At("", "JSON illisible.")
	if !utf8.Valid(content) {
		return nil, unreadable
	}
	decoder := json.NewDecoder(bytes.NewReader(content))
	decoder.UseNumber()
	var value any
	if err := decoder.Decode(&value); err != nil {
		return nil, unreadable
	}
	if _, err := decoder.Token(); !errors.Is(err, io.EOF) {
		return nil, unreadable
	}
	value = numbers(value)
	return value, readable(value, "")
}

func numbers(value any) any {
	switch value := value.(type) {
	case json.Number:
		return number(value)
	case map[string]any:
		for key, child := range value {
			value[key] = numbers(child)
		}
	case []any:
		for i, child := range value {
			value[i] = numbers(child)
		}
	}
	return value
}

func number(value json.Number) any {
	if whole, err := strconv.ParseInt(value.String(), 10, 64); err == nil {
		return json.Number(strconv.FormatInt(whole, 10))
	}
	float, err := value.Float64()
	if err != nil {
		// Hors des limites : la borne la plus proche, que le schéma refusera.
		return math.Copysign(math.MaxFloat64, float)
	}
	if float == math.Trunc(float) && math.Abs(float) < 1<<53 {
		return json.Number(strconv.FormatInt(int64(float), 10))
	}
	return float
}

// readable refuse le caractère nul, que PostgreSQL ne sait pas enregistrer.
func readable(value any, pointer string) error {
	refused := problem.At(pointer, "Caractère interdit.")
	switch value := value.(type) {
	case string:
		if strings.ContainsRune(value, 0) || !utf8.ValidString(value) {
			return refused
		}
	case map[string]any:
		for key, child := range value {
			if strings.ContainsRune(key, 0) {
				return refused
			}
			if err := readable(child, pointer+"/"+escape(key)); err != nil {
				return err
			}
		}
	case []any:
		for i, child := range value {
			if err := readable(child, pointer+"/"+strconv.Itoa(i)); err != nil {
				return err
			}
		}
	}
	return nil
}

var (
	uuidField = regexp.MustCompile(`_ids?$|^map_pool$`)
	timeField = regexp.MustCompile(`_at$|^proposed_for$`)
	uuidText  = regexp.MustCompile(`(?i)^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$`)
)

// canonical met les UUID en minuscules et les dates en UTC ; name est le champ qui porte la valeur.
func canonical(value any, name, pointer string) (any, error) {
	var err error
	switch value := value.(type) {
	case string:
		if uuidField.MatchString(name) && uuidText.MatchString(value) {
			return strings.ToLower(value), nil
		}
		if timeField.MatchString(name) {
			return date(value, pointer)
		}
	case map[string]any:
		if name == "game_accounts" {
			return value, nil // les noms y sont libres
		}
		for key, child := range value {
			if value[key], err = canonical(child, key, pointer+"/"+escape(key)); err != nil {
				return nil, err
			}
		}
	case []any:
		for i, child := range value {
			if value[i], err = canonical(child, name, pointer+"/"+strconv.Itoa(i)); err != nil {
				return nil, err
			}
		}
	}
	return value, nil
}

func date(value, pointer string) (any, error) {
	at, err := time.Parse(time.RFC3339Nano, strings.ToUpper(value))
	if err != nil {
		return nil, problem.At(pointer, "Format incorrect.")
	}
	at = at.UTC()
	if at.Year() < 1 || at.Year() > 9999 {
		return nil, problem.At(pointer, "Date hors limites.")
	}
	return at.Format(time.RFC3339Nano), nil
}

func escape(part string) string {
	return strings.NewReplacer("~", "~0", "/", "~1").Replace(part)
}
