package engine

import (
	"encoding/json"
	"fmt"
	"slices"
)

type Criterion string

const (
	CritPoints     Criterion = "points"
	CritHeadToHead Criterion = "head_to_head"
	CritGameDiff   Criterion = "game_diff"
	CritScoreDiff  Criterion = "score_diff"
	CritScoreFor   Criterion = "score_for"
	CritWins       Criterion = "wins"
	CritLosses     Criterion = "losses"
	CritBuchholz   Criterion = "buchholz"
	CritCountback  Criterion = "countback"
	CritLastGame   Criterion = "last_game"
)

type Points struct {
	Win     int `json:"win"`
	Draw    int `json:"draw"`
	Loss    int `json:"loss"`
	Forfeit int `json:"forfeit"`
}

// Config est la configuration complète d'un format, valeurs par défaut comprises.
type Config interface {
	// check contrôle ce qui ne dépend pas de l'effectif.
	check(Ruleset) error
}

type RoundRobinConfig struct {
	Groups       int         `json:"groups"`
	Legs         int         `json:"legs"`
	BestOf       int         `json:"best_of"`
	Points       Points      `json:"points"`
	TieBreakers  []Criterion `json:"tie_breakers"`
	OnWithdrawal string      `json:"on_withdrawal"`
}

type BestOfOverride struct {
	Bracket       GroupKind `json:"bracket"`
	RoundsFromEnd *int      `json:"rounds_from_end,omitempty"`
	BestOf        int       `json:"best_of"`
}

type SingleEliminationConfig struct {
	BestOf     int              `json:"best_of"`
	Overrides  []BestOfOverride `json:"best_of_overrides"`
	ThirdPlace bool             `json:"third_place_match"`
	StopAt     int              `json:"stop_at"`
}

type DoubleEliminationConfig struct {
	BestOf          int              `json:"best_of"`
	Overrides       []BestOfOverride `json:"best_of_overrides"`
	GrandFinal      string           `json:"grand_final"`
	LosersFromRound int              `json:"losers_from_round"`
}

type SwissConfig struct {
	Rounds            *int        `json:"rounds,omitempty"`
	WinsToAdvance     *int        `json:"wins_to_advance,omitempty"`
	LossesToEliminate *int        `json:"losses_to_eliminate,omitempty"`
	FirstRound        string      `json:"first_round"`
	Points            Points      `json:"points"`
	BestOf            int         `json:"best_of"`
	BestOfDecisive    *int        `json:"best_of_decisive,omitempty"`
	TieBreakers       []Criterion `json:"tie_breakers"`
}

type FFARound struct {
	Games          int  `json:"games"`
	HeatSize       *int `json:"heat_size,omitempty"`
	AdvancePerHeat *int `json:"advance_per_heat,omitempty"`
	BestNext       int  `json:"best_next"`
}

type FFAConfig struct {
	HeatSize    int         `json:"heat_size"`
	PointsTable []int       `json:"points_table"`
	CarryPoints bool        `json:"carry_points"`
	TieBreakers []Criterion `json:"tie_breakers"`
	Rounds      []FFARound  `json:"rounds"`
}

// LadderConfig : une limite nulle est désactivée.
type LadderConfig struct {
	RatingSystem        string `json:"rating_system"`
	InitialRating       int    `json:"initial_rating"`
	KFactor             int    `json:"k_factor"`
	MaxDiff             int    `json:"max_diff"`
	MaxOpenChallenges   *int   `json:"max_open_challenges"`
	MaxRatingGap        *int   `json:"max_rating_gap"`
	ChallengeExpiryHour *int   `json:"challenge_expiry_hours"`
	RematchCooldownHour *int   `json:"rematch_cooldown_hours"`
	InactivityDays      *int   `json:"inactivity_days"`
}

// ParseConfig complète une configuration enregistrée et contrôle sa cohérence.
func ParseConfig(kind StageType, raw []byte, ruleset Ruleset) (Config, error) {
	if len(raw) == 0 {
		raw = []byte("{}")
	}
	var config Config
	switch kind {
	case RoundRobin:
		config = &RoundRobinConfig{
			Groups: 1, Legs: 1, BestOf: ruleset.BestOf, OnWithdrawal: "forfeit_remaining", Points: Points{Win: 3, Draw: 1},
			TieBreakers: []Criterion{CritPoints, CritHeadToHead, CritGameDiff, CritScoreDiff, CritWins},
		}
	case SingleElimination:
		config = &SingleEliminationConfig{BestOf: ruleset.BestOf, Overrides: []BestOfOverride{}, StopAt: 1}
	case DoubleElimination:
		config = &DoubleEliminationConfig{BestOf: ruleset.BestOf, Overrides: []BestOfOverride{}, GrandFinal: "single", LosersFromRound: 1}
	case Swiss:
		config = &SwissConfig{
			FirstRound: "slide", BestOf: ruleset.BestOf, Points: Points{Win: 2, Draw: 1},
			TieBreakers: []Criterion{CritPoints, CritLosses, CritBuchholz, CritHeadToHead, CritGameDiff, CritScoreDiff},
		}
	case FFAPoints:
		config = &FFAConfig{TieBreakers: []Criterion{CritPoints, CritCountback, CritLastGame}}
	case LadderStage:
		config = &LadderConfig{
			RatingSystem: "elo", InitialRating: 1000, KFactor: 32, MaxDiff: 400,
			MaxOpenChallenges: ptr(3), ChallengeExpiryHour: ptr(72), RematchCooldownHour: ptr(24), InactivityDays: ptr(30),
		}
	default:
		return nil, fmt.Errorf("type d'étape inconnu : %q", kind)
	}
	if err := json.Unmarshal(raw, config); err != nil {
		return nil, fmt.Errorf("configuration illisible : %w", err)
	}
	switch c := config.(type) {
	case *SwissConfig:
		if c.WinsToAdvance != nil && c.BestOfDecisive == nil {
			c.BestOfDecisive = ptr(c.BestOf)
		}
	case *FFAConfig:
		for i := range c.Rounds {
			if c.Rounds[i].Games == 0 {
				c.Rounds[i].Games = 1
			}
		}
	}
	if err := config.check(ruleset); err != nil {
		return nil, err
	}
	return config, nil
}

func ptr[T any](v T) *T { return &v }

func require(condition bool, code Error) error {
	if condition {
		return nil
	}
	return code
}

func onlyCriteria(used []Criterion, allowed ...Criterion) bool {
	return !slices.ContainsFunc(used, func(c Criterion) bool { return !slices.Contains(allowed, c) })
}

func (c *RoundRobinConfig) check(Ruleset) error {
	return require(c.Groups >= 1 && c.BestOf >= 1 && onlyCriteria(c.TieBreakers,
		CritPoints, CritHeadToHead, CritGameDiff, CritScoreDiff, CritScoreFor, CritWins, CritLosses), ErrInvalidConfig)
}

// oddSeries : sans nul possible, une série au nombre de manches pair peut rester sans vainqueur.
func oddSeries(bestOf int, overrides []BestOfOverride) bool {
	return bestOf%2 == 1 && !slices.ContainsFunc(overrides, func(o BestOfOverride) bool { return o.BestOf%2 == 0 })
}

func (c *SingleEliminationConfig) check(r Ruleset) error {
	return require((r.Decision != ByGames || oddSeries(c.BestOf, c.Overrides)) && (!c.ThirdPlace || c.StopAt == 1), ErrInvalidConfig)
}

func (c *DoubleEliminationConfig) check(r Ruleset) error {
	return require(r.Decision != ByGames || oddSeries(c.BestOf, c.Overrides), ErrInvalidConfig)
}

func (c *SwissConfig) check(Ruleset) error {
	if !onlyCriteria(c.TieBreakers, CritPoints, CritLosses, CritBuchholz, CritHeadToHead, CritGameDiff, CritScoreDiff, CritScoreFor, CritWins) {
		return ErrInvalidConfig
	}
	if (c.WinsToAdvance == nil) != (c.LossesToEliminate == nil) {
		return ErrInvalidConfig
	}
	if c.WinsToAdvance == nil {
		return nil
	}
	return require(*c.WinsToAdvance >= 1 && *c.LossesToEliminate >= 1 && c.BestOf%2 == 1 && *c.BestOfDecisive%2 == 1, ErrInvalidConfig)
}

func (c *FFAConfig) check(Ruleset) error {
	if len(c.Rounds) == 0 || !onlyCriteria(c.TieBreakers, CritPoints, CritCountback, CritLastGame) {
		return ErrInvalidConfig
	}
	for i := 1; i < len(c.PointsTable); i++ {
		if c.PointsTable[i] > c.PointsTable[i-1] {
			return ErrInvalidConfig
		}
	}
	for i, round := range c.Rounds {
		last, size := i == len(c.Rounds)-1, c.heatSize(round)
		if round.Games < 1 || size < 2 || last != (round.AdvancePerHeat == nil) {
			return ErrInvalidConfig
		}
		if last && round.BestNext != 0 || !last && (*round.AdvancePerHeat < 1 || *round.AdvancePerHeat >= size) {
			return ErrInvalidConfig
		}
	}
	return nil
}

func (c *FFAConfig) heatSize(round FFARound) int {
	if round.HeatSize != nil {
		return *round.HeatSize
	}
	return c.HeatSize
}

func (c *LadderConfig) check(Ruleset) error {
	return require(c.RatingSystem == "elo" && (c.InactivityDays == nil || *c.InactivityDays >= 1), ErrInvalidConfig)
}
