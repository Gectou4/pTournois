package httpapi

import (
	"encoding/json"
	"fmt"
	"strings"

	"github.com/google/uuid"

	"github.com/Gectou4/pTournois/api-go/internal/auth"
	"github.com/Gectou4/pTournois/api-go/internal/competition"
	"github.com/Gectou4/pTournois/api-go/internal/db"
	"github.com/Gectou4/pTournois/api-go/internal/problem"
)

type gameView struct {
	ID           uuid.UUID `json:"id"`
	Name         string    `json:"name"`
	Abbreviation string    `json:"abbreviation"`
}

type gameDetail struct {
	gameView
	Maps    []itemView `json:"maps"`
	Options []itemView `json:"options"`
}

type itemView struct {
	ID       uuid.UUID `json:"id"`
	Kind     string    `json:"kind,omitempty"` // options seulement
	Name     string    `json:"name"`
	Archived bool      `json:"archived"`
}

func (s *Server) listGames(c *call) (*reply, error) {
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	after, id, err := c.afterName()
	if err != nil {
		return nil, err
	}
	rows, err := s.store.ListGames(c.ctx(), db.ListGamesParams{Q: c.search(), After: after, AfterID: id, Rows: c.limit() + 1})
	if err != nil {
		return nil, err
	}
	return ok(paginate(rows, c.limit(),
		func(row db.ListGamesRow) gameView { return gameView{row.Game.ID, row.Game.Name, row.Game.Abbreviation} },
		func(row db.ListGamesRow) []string { return []string{row.Sort, row.Game.ID.String()} }))
}

func (c *call) game(id uuid.UUID) (*reply, error) {
	row, err := c.store.GetGame(c.ctx(), id)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	maps, err := c.store.ListMaps(c.ctx(), id)
	if err != nil {
		return nil, err
	}
	options, err := c.store.ListOptions(c.ctx(), id)
	if err != nil {
		return nil, err
	}
	return ok(gameDetail{
		gameView{row.ID, row.Name, row.Abbreviation},
		each(maps, func(m db.GameMap) itemView { return itemView{ID: m.ID, Name: m.Name, Archived: m.Archived} }),
		each(options, func(o db.GameOption) itemView { return itemView{o.ID, o.Kind, o.Name, o.Archived} }),
	})
}

func (s *Server) getGame(c *call) (*reply, error) { return c.game(c.id("game_id")) }

type gameInput struct {
	Name         string       `json:"name"`
	Abbreviation string       `json:"abbreviation"`
	Maps         []string     `json:"maps"`
	Options      []gameOption `json:"options"`
}

type gameOption struct {
	Kind string `json:"kind"`
	Name string `json:"name"`
}

// key : deux noms qui ne diffèrent que par la casse désignent la même chose.
func (o gameOption) key() gameOption { return gameOption{o.Kind, strings.ToLower(o.Name)} }

func (i gameInput) check() error {
	seen := map[gameOption]bool{}
	once := func(option gameOption, pointer string) error {
		if seen[option.key()] {
			return problem.At(pointer, "Élément en double.")
		}
		seen[option.key()] = true
		return nil
	}
	for n, name := range i.Maps {
		if err := once(gameOption{"", name}, fmt.Sprintf("/maps/%d", n)); err != nil {
			return err
		}
	}
	for n, option := range i.Options {
		if err := once(option, fmt.Sprintf("/options/%d", n)); err != nil {
			return err
		}
	}
	return nil
}

func (s *Server) createGame(c *call) (*reply, error) {
	if err := c.requireRole(auth.Admin); err != nil {
		return nil, err
	}
	var input gameInput
	if err := c.body(&input); err != nil {
		return nil, err
	}
	if err := input.check(); err != nil {
		return nil, err
	}
	id := db.NewID()
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		if err := q.CreateGame(c.ctx(), db.CreateGameParams{ID: id, Name: input.Name, Abbreviation: input.Abbreviation}); err != nil {
			return err
		}
		return c.replaceItems(q, id, input)
	}); err != nil {
		return nil, err
	}
	response, err := c.game(id)
	return created(response, err, "/games/"+id.String())
}

func (s *Server) replaceGame(c *call) (*reply, error) {
	if err := c.requireRole(auth.Admin); err != nil {
		return nil, err
	}
	id := c.id("game_id")
	if err := s.store.Atomic(c.ctx(), func(q *db.Queries) error {
		if _, err := q.LockGame(c.ctx(), id); err != nil {
			return competition.NotFound(err)
		}
		var input gameInput
		if err := c.body(&input); err != nil {
			return err
		}
		if err := input.check(); err != nil {
			return err
		}
		if err := q.UpdateGame(c.ctx(), db.UpdateGameParams{ID: id, Name: input.Name, Abbreviation: input.Abbreviation}); err != nil {
			return err
		}
		return c.replaceItems(q, id, input)
	}); err != nil {
		return nil, err
	}
	return c.game(id)
}

// replaceItems garde l'identifiant d'un nom déjà connu ; un nom retiré est supprimé, ou archivé s'il a servi.
func (c *call) replaceItems(q *db.Queries, game uuid.UUID, input gameInput) error {
	maps, err := q.ListMaps(c.ctx(), game)
	if err != nil {
		return err
	}
	options, err := q.ListOptions(c.ctx(), game)
	if err != nil {
		return err
	}
	known := map[gameOption]uuid.UUID{}
	for _, m := range maps {
		known[gameOption{"", m.Name}.key()] = m.ID
	}
	for _, o := range options {
		known[gameOption{o.Kind, o.Name}.key()] = o.ID
	}
	wanted := append([]gameOption{}, input.Options...)
	for _, name := range input.Maps {
		wanted = append(wanted, gameOption{"", name})
	}
	for _, item := range wanted {
		id, exists := known[item.key()]
		delete(known, item.key())
		switch {
		case exists && item.Kind == "":
			err = q.RestoreMap(c.ctx(), db.RestoreMapParams{ID: id, Name: item.Name})
		case exists:
			err = q.RestoreOption(c.ctx(), db.RestoreOptionParams{ID: id, Name: item.Name})
		case item.Kind == "":
			err = q.CreateMap(c.ctx(), db.CreateMapParams{ID: db.NewID(), GameID: game, Name: item.Name})
		default:
			err = q.CreateOption(c.ctx(), db.CreateOptionParams{ID: db.NewID(), GameID: game, Kind: item.Kind, Name: item.Name})
		}
		if err != nil {
			return err
		}
	}
	for item, id := range known {
		drop, archive := q.DropOption, q.ArchiveOption
		if item.Kind == "" {
			drop, archive = q.DropMap, q.ArchiveMap
		}
		dropped, err := drop(c.ctx(), id)
		if err == nil && dropped == 0 {
			err = archive(c.ctx(), id)
		}
		if err != nil {
			return err
		}
	}
	return nil
}

// ── Préréglages ─────────────────────────────────────────────────────────────

type presetView struct {
	ID            uuid.UUID       `json:"id"`
	GameID        *uuid.UUID      `json:"game_id"`
	Name          string          `json:"name"`
	Participation string          `json:"participation"`
	Ruleset       json.RawMessage `json:"ruleset"`
	Stages        json.RawMessage `json:"stages"`
}

func viewPreset(row db.Preset) presetView {
	return presetView{row.ID, row.GameID, row.Name, row.Participation, row.Ruleset, row.Stages}
}

func (s *Server) listPresets(c *call) (*reply, error) {
	if err := c.readQuery(); err != nil {
		return nil, err
	}
	rows, err := s.store.ListPresets(c.ctx(), c.uuid("game_id"))
	if err != nil {
		return nil, err
	}
	return ok(list[presetView]{each(rows, viewPreset)})
}

func (s *Server) getPreset(c *call) (*reply, error) {
	row, err := s.store.GetPreset(c.ctx(), c.id("preset_id"))
	if err != nil {
		return nil, competition.NotFound(err)
	}
	return ok(viewPreset(row))
}

// presetInput lit et contrôle un préréglage.
func (c *call) presetInput(id uuid.UUID) (db.UpdatePresetParams, error) {
	var input struct {
		GameID        *uuid.UUID               `json:"game_id"`
		Name          string                   `json:"name"`
		Participation string                   `json:"participation"`
		Ruleset       json.RawMessage          `json:"ruleset"`
		Stages        []competition.StageInput `json:"stages"`
	}
	if err := c.body(&input); err != nil {
		return db.UpdatePresetParams{}, err
	}
	if input.GameID != nil {
		if _, err := c.store.GetGame(c.ctx(), *input.GameID); err != nil {
			return db.UpdatePresetParams{}, unknown(err, "/game_id", "Jeu inconnu.")
		}
	}
	ruleset, err := competition.ParseRuleset(input.Ruleset)
	if err != nil {
		return db.UpdatePresetParams{}, err
	}
	if err := competition.CheckRuleset(c.ctx(), c.store, ruleset, input.Participation, input.GameID); err != nil {
		return db.UpdatePresetParams{}, err
	}
	if err := competition.CheckStages(input.Stages, ruleset); err != nil {
		return db.UpdatePresetParams{}, err
	}
	stages, err := json.Marshal(input.Stages)
	return db.UpdatePresetParams{
		ID: id, GameID: input.GameID, Name: input.Name, Participation: input.Participation, Ruleset: input.Ruleset, Stages: stages,
	}, err
}

func (s *Server) createPreset(c *call) (*reply, error) {
	if err := c.requireRole(auth.Admin); err != nil {
		return nil, err
	}
	input, err := c.presetInput(db.NewID())
	if err != nil {
		return nil, err
	}
	row, err := s.store.CreatePreset(c.ctx(), db.CreatePresetParams(input))
	return created(&reply{body: viewPreset(row)}, err, "/presets/"+row.ID.String())
}

func (s *Server) replacePreset(c *call) (*reply, error) {
	if err := c.requireRole(auth.Admin); err != nil {
		return nil, err
	}
	if _, err := s.getPreset(c); err != nil {
		return nil, err
	}
	input, err := c.presetInput(c.id("preset_id"))
	if err != nil {
		return nil, err
	}
	row, err := s.store.UpdatePreset(c.ctx(), input)
	if err != nil {
		return nil, competition.NotFound(err)
	}
	return ok(viewPreset(row))
}

func (s *Server) deletePreset(c *call) (*reply, error) {
	if err := c.requireRole(auth.Admin); err != nil {
		return nil, err
	}
	return deleted(s.store.DeletePreset(c.ctx(), c.id("preset_id")))
}
