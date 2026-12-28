package engine

import (
	"cmp"
	"slices"
)

const maxFFA = 1024

// ffa : heats à plusieurs, classés aux points (formats/ffa-points.md).
type ffa struct {
	config *FFAConfig
	heats  map[string][]Row // classement de chaque heat
}

func newFFA(c *FFAConfig, count int) (*ffa, error) {
	switch {
	case count < 2:
		return nil, ErrNotEnoughEntries
	case count > maxFFA:
		return nil, ErrInvalidConfig
	}
	return &ffa{config: c}, nil
}

func (f *ffa) settle(s *Stage) error {
	f.heats = make(map[string][]Row, len(s.matches))
	carried := map[string]int{}
	// Les heats viennent par tour : les points d'un tour sont connus avant ceux du suivant.
	for _, heat := range s.matches {
		rows := f.rank(s, heat, carried)
		f.heats[heat.Key] = rows
		if f.config.CarryPoints {
			for _, row := range rows {
				carried[row.Entry] = row.Points
			}
		}
		if _, done := s.results[heat.Key]; !done {
			heat.reset(Ready)
			continue
		}
		heat.reset(Completed)
		heat.Outcome, heat.Winner = Played, rows[0].Entry
		for _, row := range rows {
			slot := &heat.Slots[slices.IndexFunc(heat.Slots, func(slot Slot) bool { return slot.Entry == row.Entry })]
			slot.Score, slot.Rank = ptr(row.Points), ptr(row.Rank)
		}
	}
	return nil
}

func (f *ffa) rank(s *Stage, heat *Match, carried map[string]int) []Row {
	entries := heat.Present()
	rows := make(map[string]*Row, len(entries))
	places := make(map[string][]int, len(entries)) // nombre de premières places, de deuxièmes, etc.
	last := make(map[string]int, len(entries))
	position := make(map[string]int, len(entries))
	for i, entry := range entries {
		rows[entry] = &Row{Entry: entry, Played: heat.BestOf, Points: carried[entry]}
		places[entry] = make([]int, len(entries))
		position[entry] = i
	}
	for _, game := range s.results[heat.Key].Games {
		values := slices.Clone(game)
		for i, entry := range entries {
			// Un participant retiré avant la fin du heat est non classé partout.
			if s.gone(entry, heat) {
				values[i] = nil
			}
		}
		for i, entry := range entries {
			if values[i] == nil {
				last[entry] = len(entries) + 1
				continue
			}
			better := 0
			for _, other := range values {
				if other != nil && (s.ruleset.Unit.lowestWins() && *other < *values[i] || !s.ruleset.Unit.lowestWins() && *other > *values[i]) {
					better++
				}
			}
			if better < len(f.config.PointsTable) {
				rows[entry].Points += f.config.PointsTable[better]
			}
			places[entry][better]++
			last[entry] = better + 1
		}
	}
	for _, entry := range entries {
		rows[entry].Wins = places[entry][0]
	}
	order := ranking{
		seed: func(entry string) int { return position[entry] },
		value: func(entry string, criterion Criterion) []int {
			switch criterion {
			case CritCountback:
				return places[entry]
			case CritLastGame:
				return []int{-last[entry]}
			}
			return []int{rows[entry].Points}
		},
	}.order(entries, f.config.TieBreakers)
	return numbered(rows, order)
}

func (f *ffa) checkResult(_ *Stage, heat *Match, r Result) error {
	complete := !slices.ContainsFunc(r.Games, func(game []*int) bool { return len(game) != len(heat.Slots) })
	return require(len(r.Games) == heat.BestOf && complete, ErrInvalidResult)
}

func (f *ffa) checkCorrection(s *Stage, heat *Match) error {
	return require(heat.Round == s.round(), ErrDownstreamStarted)
}

func (f *ffa) complete(s *Stage) bool {
	if s.round() == 0 || !s.roundDone() {
		return false
	}
	if s.round() == len(f.config.Rounds) {
		return true
	}
	next, err := f.next(s)
	return err == nil && len(next) == 0
}

// next donne les qualifiés du tour en cours.
func (f *ffa) next(s *Stage) ([]string, error) {
	var groups []Standing
	for _, heat := range s.matches {
		if heat.Round == s.round() {
			groups = append(groups, Standing{Group: heat.Position, Rows: s.remaining(f.heats[heat.Key])})
		}
	}
	round := f.config.Rounds[s.round()-1]
	return Rule{PerGroup: *round.AdvancePerHeat, BestNext: round.BestNext}.selectFrom(groups, byPoints, byWins)
}

func (f *ffa) build(s *Stage) error {
	if !s.roundDone() {
		return ErrRoundNotComplete
	}
	if f.complete(s) {
		return ErrStageComplete
	}
	entries := slices.DeleteFunc(slices.Clone(s.entries), func(entry string) bool { return s.withdrawn[entry] != nil })
	if s.round() > 0 {
		var err error
		if entries, err = f.next(s); err != nil {
			return err
		}
	}
	number := s.round() + 1
	round := f.config.Rounds[number-1]
	size := f.config.heatSize(round)
	for i, heat := range Serpentine(entries, (len(entries)+size-1)/size) {
		s.add(&Match{
			Key: key("H", number, i+1), Kind: KindFFA, Group: 1, Round: number, Position: i + 1,
			BestOf: round.Games, Slots: direct(heat...),
		})
	}
	return nil
}

func (f *ffa) standings(s *Stage) []Standing {
	latest := make(map[string]Row, len(s.entries))
	for _, heat := range s.matches {
		if heat.State != Completed && heat.Round != 1 {
			continue
		}
		// Le tour le plus avancé remplace les précédents.
		for _, row := range f.heats[heat.Key] {
			row.Round, row.HeatRank = heat.Round, row.Rank
			latest[row.Entry] = row
		}
	}
	rows := make([]Row, 0, len(latest))
	for _, entry := range s.entries {
		if row, ok := latest[entry]; ok {
			rows = append(rows, row)
		}
	}
	slices.SortStableFunc(rows, func(a, b Row) int {
		return cmp.Or(cmp.Compare(b.Round, a.Round), cmp.Compare(a.HeatRank, b.HeatRank), compareRatio(b, a, byPoints))
	})
	for i := range rows {
		rows[i].Rank = i + 1
	}
	return []Standing{{Group: 1, Rows: rows}}
}

func (f *ffa) qualifiers(s *Stage, rule Rule) ([]string, error) {
	if rule.BestNext != 0 {
		return nil, ErrInvalidConfig
	}
	rows := s.remaining(f.standings(s)[0].Rows)
	return entriesOf(rows[:min(rule.PerGroup, len(rows))]), nil
}

// statuses : éliminé s'il est absent du dernier tour généré.
func (f *ffa) statuses(s *Stage) map[string]EntryStatus {
	statuses := s.allActive()
	if s.round() < 2 {
		return statuses
	}
	present := map[string]bool{}
	for _, heat := range s.matches {
		if heat.Round == s.round() {
			for _, entry := range heat.Present() {
				present[entry] = true
			}
		}
	}
	for entry := range statuses {
		if !present[entry] {
			statuses[entry] = Eliminated
		}
	}
	return statuses
}
