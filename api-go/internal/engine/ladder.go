package engine

import (
	"cmp"
	"math"
	"slices"
	"time"
)

// Duel est une rencontre validée d'un ladder.
type Duel struct {
	A, B        string
	Result      Result
	CompletedAt time.Time
}

// LadderRow est une ligne de classement ; LastPlayedAt est nul sans rencontre.
type LadderRow struct {
	Rank         int // 0 : inactif
	Entry        string
	Rating       int
	Wins         int
	Draws        int
	Losses       int
	LastPlayedAt time.Time
}

// Ladder rejoue les rencontres validées, dans leur ordre de validation (formats/ladder.md).
type Ladder struct {
	config  *LadderConfig
	entries []string
	seeds   map[string]int
	ruleset Ruleset
	initial map[string]int // cotes de départ importées
	keys    []string       // ordre de validation
	duels   map[string]*Duel
	closed  bool
}

func NewLadder(config []byte, entries []string, ruleset Ruleset, initial map[string]int) (*Ladder, error) {
	parsed, err := ParseConfig(LadderStage, config, ruleset)
	if err != nil {
		return nil, err
	}
	l := &Ladder{
		config: parsed.(*LadderConfig), entries: slices.Clone(entries), seeds: make(map[string]int, len(entries)),
		ruleset: ruleset, initial: initial, duels: map[string]*Duel{},
	}
	for i, entry := range entries {
		l.seeds[entry] = i + 1
	}
	return l, nil
}

// Record ajoute ou remplace une rencontre ; une rencontre annulée (nil) garde sa position dans le rejeu.
func (l *Ladder) Record(key string, duel *Duel) error {
	if l.closed {
		return ErrStageComplete
	}
	if duel != nil {
		if duel.A == duel.B || l.seeds[duel.A] == 0 || l.seeds[duel.B] == 0 {
			return ErrInvalidResult
		}
		if _, err := ScoreOf(l.ruleset, l.ruleset.BestOf, duel.Result, true); err != nil {
			return err
		}
	}
	if _, known := l.duels[key]; !known {
		l.keys = append(l.keys, key)
	}
	l.duels[key] = duel
	return nil
}

func (l *Ladder) Close()         { l.closed = true }
func (l *Ladder) Complete() bool { return l.closed }

// Ratings rejoue toutes les rencontres depuis les cotes de départ.
func (l *Ladder) Ratings() (map[string]*LadderRow, error) {
	rows := make(map[string]*LadderRow, len(l.entries))
	for _, entry := range l.entries {
		rating, ok := l.initial[entry]
		if !ok {
			rating = l.config.InitialRating
		}
		rows[entry] = &LadderRow{Entry: entry, Rating: rating}
	}
	for _, key := range l.keys {
		duel := l.duels[key]
		if duel == nil {
			continue
		}
		score, err := ScoreOf(l.ruleset, l.ruleset.BestOf, duel.Result, true)
		if err != nil {
			return nil, err
		}
		a, b := rows[duel.A], rows[duel.B]
		for _, row := range []*LadderRow{a, b} {
			if duel.CompletedAt.After(row.LastPlayedAt) {
				row.LastPlayedAt = duel.CompletedAt
			}
		}
		if score.Outcome == DoubleForfeit {
			continue
		}
		halfPoints := 1
		switch score.Winner {
		case 0:
			halfPoints = 2
			a.Wins++
			b.Losses++
		case 1:
			halfPoints = 0
			b.Wins++
			a.Losses++
		default:
			a.Draws++
			b.Draws++
		}
		delta := EloDelta(a.Rating, b.Rating, halfPoints, l.config.KFactor, l.config.MaxDiff)
		a.Rating += delta
		b.Rating -= delta
	}
	return rows, nil
}

// Standings sépare les participants classés des inactifs et des retirés.
func (l *Ladder) Standings(asOf time.Time, joinedAt map[string]time.Time, withdrawn map[string]bool) (active, inactive []LadderRow, err error) {
	rows, err := l.Ratings()
	if err != nil {
		return nil, nil, err
	}
	order := slices.Clone(l.entries)
	slices.SortFunc(order, func(x, y string) int {
		a, b := rows[x], rows[y]
		return cmp.Or(cmp.Compare(b.Rating, a.Rating), cmp.Compare(b.Wins, a.Wins), cmp.Compare(a.Losses, b.Losses), cmp.Compare(l.seeds[x], l.seeds[y]))
	})
	for _, entry := range order {
		row := *rows[entry]
		since := row.LastPlayedAt
		if since.IsZero() {
			since = joinedAt[entry]
		}
		idle := l.config.InactivityDays != nil && !since.Add(time.Duration(*l.config.InactivityDays)*24*time.Hour).After(asOf)
		if idle || withdrawn[entry] {
			inactive = append(inactive, row)
			continue
		}
		row.Rank = len(active) + 1
		active = append(active, row)
	}
	return active, inactive, nil
}

func (l *Ladder) Qualifiers(rule Rule, asOf time.Time, joinedAt map[string]time.Time, withdrawn map[string]bool) ([]string, error) {
	if !l.closed {
		return nil, ErrStageNotComplete
	}
	active, _, err := l.Standings(asOf, joinedAt, withdrawn)
	if err != nil {
		return nil, err
	}
	var entries []string
	for _, row := range active[:min(rule.PerGroup, len(active))] {
		entries = append(entries, row.Entry)
	}
	return entries, nil
}

// EloDelta : halfPoints vaut 2 si A gagne, 1 pour un nul, 0 si A perd.
func EloDelta(ratingA, ratingB, halfPoints, kFactor, maxDiff int) int {
	diff := max(-maxDiff, min(maxDiff, ratingB-ratingA))
	// Les conversions explicites interdisent au compilateur de fusionner multiplication et addition.
	power := float64(math.Pow(10, float64(diff)/400))
	expected := float64(1 / float64(1+power))
	raw := float64(float64(kFactor) * float64(float64(halfPoints)/2-expected))
	rounded := int(math.Floor(math.Abs(raw) + 0.5))
	if raw < 0 {
		return -rounded
	}
	return rounded
}
