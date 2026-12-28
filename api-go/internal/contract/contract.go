// Package contract lit contract/openapi.yaml : routes, droits d'accès et schémas viennent de lui seul.
package contract

import (
	"encoding/json"
	"fmt"
	"mime"
	"net/url"
	"os"
	"regexp"
	"slices"
	"strconv"
	"strings"

	"github.com/santhosh-tekuri/jsonschema/v6"
	"go.yaml.in/yaml/v4"

	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

const uri = "https://ptournois.invalid/openapi.json"

// Access dit si une opération demande un compte.
type Access int

const (
	Public Access = iota
	Optional
	Required
)

type Contract struct {
	Version    string
	Operations []*Operation
	ruleset    *jsonschema.Schema
}

type Operation struct {
	ID     string
	Method string
	Path   string // forme de net/http : /teams/{team_id}
	Access Access
	Status []string // réponses déclarées
	bodies map[string]*jsonschema.Schema
	query  []parameter
}

type parameter struct {
	name     string
	integer  bool
	fallback any
	schema   *jsonschema.Schema
}

type document struct {
	Info struct {
		Version string `json:"version"`
	} `json:"info"`
	Security   []map[string]any                      `json:"security"`
	Paths      map[string]map[string]json.RawMessage `json:"paths"`
	Components struct {
		Parameters map[string]parameterObject `json:"parameters"`
	} `json:"components"`
}

type operationObject struct {
	OperationID string              `json:"operationId"`
	Security    *[]map[string]any   `json:"security"`
	Parameters  []parameterObject   `json:"parameters"`
	Responses   map[string]struct{} `json:"responses"`
	RequestBody struct {
		Content map[string]struct{} `json:"content"`
	} `json:"requestBody"`
}

type parameterObject struct {
	Ref    string `json:"$ref"`
	Name   string `json:"name"`
	In     string `json:"in"`
	Schema struct {
		Type    any `json:"type"`
		Default any `json:"default"`
	} `json:"schema"`
}

// Load lit le contrat et compile ses schémas ; un contrat illisible empêche le démarrage.
func Load(path string) (*Contract, error) {
	content, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("contrat : %w", err)
	}
	var tree any
	if err := yaml.Unmarshal(content, &tree); err != nil {
		return nil, fmt.Errorf("contrat : %w", err)
	}
	encoded, err := json.Marshal(tree)
	if err != nil {
		return nil, fmt.Errorf("contrat : %w", err)
	}
	var doc document
	if err := json.Unmarshal(encoded, &doc); err != nil {
		return nil, fmt.Errorf("contrat : %w", err)
	}
	resource, err := jsonschema.UnmarshalJSON(strings.NewReader(string(encoded)))
	if err != nil {
		return nil, fmt.Errorf("contrat : %w", err)
	}
	compiler := jsonschema.NewCompiler()
	compiler.DefaultDraft(jsonschema.Draft2020)
	compiler.AssertFormat()
	if err := compiler.AddResource(uri, resource); err != nil {
		return nil, fmt.Errorf("contrat : %w", err)
	}
	c := &Contract{Version: doc.Info.Version}
	if c.ruleset, err = compile(compiler, "components", "schemas", "Ruleset"); err != nil {
		return nil, err
	}
	for path, item := range doc.Paths {
		for method, raw := range item {
			if !slices.Contains([]string{"get", "post", "put", "patch", "delete"}, method) {
				continue
			}
			operation, err := doc.operation(compiler, path, method, raw)
			if err != nil {
				return nil, fmt.Errorf("contrat, %s %s : %w", method, path, err)
			}
			c.Operations = append(c.Operations, operation)
		}
	}
	return c, nil
}

func compile(compiler *jsonschema.Compiler, pointer ...string) (*jsonschema.Schema, error) {
	fragment := ""
	for _, part := range pointer {
		fragment += "/" + escape(part)
	}
	return compiler.Compile(uri + "#" + (&url.URL{Path: fragment}).EscapedPath())
}

func (d *document) operation(compiler *jsonschema.Compiler, path, method string, raw json.RawMessage) (*Operation, error) {
	var object operationObject
	if err := json.Unmarshal(raw, &object); err != nil {
		return nil, err
	}
	operation := &Operation{
		ID: object.OperationID, Method: strings.ToUpper(method), Path: path, Access: Required, bodies: map[string]*jsonschema.Schema{},
	}
	security := d.Security
	if object.Security != nil {
		security = *object.Security
	}
	if len(security) == 0 {
		operation.Access = Public
	} else if slices.ContainsFunc(security, func(s map[string]any) bool { return len(s) == 0 }) {
		operation.Access = Optional
	}
	for status := range object.Responses {
		operation.Status = append(operation.Status, status)
	}
	for media := range object.RequestBody.Content {
		schema, err := compile(compiler, "paths", path, method, "requestBody", "content", media, "schema")
		if err != nil {
			return nil, err
		}
		operation.bodies[media] = schema
	}
	for i, object := range object.Parameters {
		pointer := []string{"paths", path, method, "parameters", strconv.Itoa(i)}
		if name, ok := strings.CutPrefix(object.Ref, "#/components/parameters/"); ok {
			pointer = []string{"components", "parameters", name}
			object = d.Components.Parameters[name]
		}
		if object.In != "query" {
			continue
		}
		schema, err := compile(compiler, append(pointer, "schema")...)
		if err != nil {
			return nil, err
		}
		operation.query = append(operation.query, parameter{object.Name, object.Schema.Type == "integer", object.Schema.Default, schema})
	}
	return operation, nil
}

// Body contrôle le corps d'une requête et le rend normalisé (voir decode).
func (o *Operation) Body(contentType string, content []byte) (json.RawMessage, error) {
	media, _, err := mime.ParseMediaType(contentType)
	schema := o.bodies[media]
	if err != nil || schema == nil {
		return nil, problem.At("", "Type de contenu non pris en charge.")
	}
	value, err := decode(content)
	if err != nil {
		return nil, err
	}
	if err := check(schema, value, ""); err != nil {
		return nil, err
	}
	value, err = canonical(value, "", "")
	if err != nil {
		return nil, err
	}
	return json.Marshal(value)
}

// CheckRuleset contrôle un ruleset complet, après la fusion d'une modification partielle.
func (c *Contract) CheckRuleset(ruleset json.RawMessage) error {
	value, err := decode(ruleset)
	if err != nil {
		return err
	}
	return check(c.ruleset, value, "/ruleset")
}

var integer = regexp.MustCompile(`^-?\d{1,18}$`)

// Query contrôle les paramètres connus et complète leurs valeurs par défaut.
func (o *Operation) Query(values url.Values) (map[string]string, error) {
	query := map[string]string{}
	for _, parameter := range o.query {
		given, present := values[parameter.name]
		var value any
		if !present {
			if parameter.fallback == nil {
				continue
			}
			value = json.Number(fmt.Sprint(parameter.fallback))
		} else {
			text := given[len(given)-1]
			value = text
			if parameter.integer && integer.MatchString(text) {
				number, _ := strconv.Atoi(text)
				value = json.Number(strconv.Itoa(number))
			}
		}
		if err := readable(value, "/"+parameter.name); err != nil {
			return nil, err
		}
		if err := check(parameter.schema, value, "/"+parameter.name); err != nil {
			return nil, err
		}
		query[parameter.name] = fmt.Sprint(value)
	}
	return query, nil
}
