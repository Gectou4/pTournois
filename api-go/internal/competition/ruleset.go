// Package competition tient les règles d'un tournoi (contract/domain.md) et relie le moteur à la base.
//
// Toute écriture passe par Service.Change : la ligne du tournoi est verrouillée, puis les échéances
// dépassées sont appliquées, avant la modification demandée.
package competition

import (
	"context"
	"encoding/json"
	"fmt"
	"slices"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/engine"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

// Ruleset réunit les règles de rencontre d'un tournoi (domain.md, § 3).
type Ruleset struct {
	Structure        string            `json:"structure"`
	RosterSize       int               `json:"roster_size"`
	Substitutes      int               `json:"substitutes"`
	BestOf           int               `json:"best_of"`
	Decision         engine.Decision   `json:"decision"`
	ResultUnit       engine.ResultUnit `json:"result_unit"`
	OptionKind       string            `json:"option_kind"`
	MapPool          []uuid.UUID       `json:"map_pool"`
	Veto             []string          `json:"veto"`
	Confirmation     string            `json:"confirmation"`
	AutoConfirmAfter *int              `json:"auto_confirm_after"`
	EvidenceRequired bool              `json:"evidence_required"`
}

// ParseRuleset lit un document déjà conforme au contrat et complète ses valeurs par défaut.
func ParseRuleset(raw json.RawMessage) (Ruleset, error) {
	ruleset := Ruleset{OptionKind: "none", Confirmation: "opponent"}
	if err := json.Unmarshal(raw, &ruleset); err != nil {
		return ruleset, fmt.Errorf("ruleset illisible : %w", err)
	}
	return ruleset, nil
}

func (r Ruleset) engine() engine.Ruleset {
	return engine.Ruleset{Decision: r.Decision, Unit: r.ResultUnit, BestOf: r.BestOf}
}

// StageInput est une étape telle que le client la décrit ; les préréglages gardent la même forme.
type StageInput struct {
	Name          string           `json:"name"`
	Type          engine.StageType `json:"type"`
	Config        json.RawMessage  `json:"config,omitempty"`
	Qualification json.RawMessage  `json:"qualification,omitempty"`
}

// config rend un objet même si le client n'en a pas donné.
func (s StageInput) config() json.RawMessage {
	if len(s.Config) == 0 {
		return json.RawMessage(`{}`)
	}
	return s.Config
}

func (s StageInput) qualification() json.RawMessage {
	if string(s.Qualification) == "null" {
		return nil
	}
	return s.Qualification
}

func inputOf(stage db.Stage) StageInput {
	return StageInput{Name: stage.Name, Type: engine.StageType(stage.Type), Config: stage.Config, Qualification: stage.Qualification}
}

type mapFinder interface {
	KnownMaps(context.Context, db.KnownMapsParams) ([]uuid.UUID, error)
}

// CheckRuleset contrôle ce que le schéma ne peut pas exprimer. game est nil pour un préréglage commun à tous les jeux.
func CheckRuleset(ctx context.Context, maps mapFinder, ruleset Ruleset, participation string, game *uuid.UUID) error {
	if participation == "solo" && ruleset.RosterSize != 1 {
		return problem.At("/ruleset/roster_size", "Un participant solo ne compte qu'un joueur.")
	}
	if len(ruleset.MapPool) == 0 {
		return nil
	}
	var known []uuid.UUID
	if game != nil {
		var err error
		if known, err = maps.KnownMaps(ctx, db.KnownMapsParams{GameID: *game, Ids: ruleset.MapPool}); err != nil {
			return err
		}
	}
	for i, id := range ruleset.MapPool {
		if !slices.Contains(known, id) {
			return problem.At(fmt.Sprintf("/ruleset/map_pool/%d", i), "Carte absente de ce jeu.")
		}
	}
	return nil
}

// CheckStages contrôle un enchaînement complet d'étapes.
func CheckStages(stages []StageInput, ruleset Ruleset) error {
	for i, stage := range stages {
		last := i == len(stages)-1
		if err := checkStage(stage, ruleset, &last, fmt.Sprintf("/stages/%d", i)); err != nil {
			return err
		}
	}
	return nil
}

// checkStage : last est nil si l'étape est contrôlée seule, sans connaître la suivante.
func checkStage(stage StageInput, ruleset Ruleset, last *bool, pointer string) error {
	config, err := engine.ParseConfig(stage.Type, stage.config(), ruleset.engine())
	if err != nil {
		return err
	}
	if (ruleset.Structure != "duel") != (stage.Type == engine.FFAPoints) {
		return problem.At(pointer+"/type", "Format incompatible avec la structure des rencontres.")
	}
	pointer += "/qualification"
	rule, qualifies, err := parseRule(stage.qualification())
	if err != nil {
		return err
	}
	if last != nil && *last == qualifies {
		if qualifies {
			return problem.At(pointer, "La dernière étape ne qualifie personne.")
		}
		return problem.At(pointer, "Règle de qualification obligatoire avant une autre étape.")
	}
	if swiss, ok := config.(*engine.SwissConfig); rule.AllAdvanced && (!ok || swiss.WinsToAdvance == nil) {
		return problem.At(pointer+"/all_advanced", "Réservé à un suisse avec seuils.")
	}
	if rule.BestNext > 0 {
		pools, ok := config.(*engine.RoundRobinConfig)
		if !ok {
			return problem.At(pointer+"/best_next", "Réservé aux poules.")
		}
		if rule.BestNext > pools.Groups {
			return problem.At(pointer+"/best_next", "Pas plus que le nombre de poules.")
		}
	}
	return nil
}

func parseRule(raw json.RawMessage) (rule engine.Rule, present bool, err error) {
	if len(raw) == 0 {
		return rule, false, nil
	}
	if err := json.Unmarshal(raw, &rule); err != nil {
		return rule, false, fmt.Errorf("règle de qualification illisible : %w", err)
	}
	return rule, true, nil
}
