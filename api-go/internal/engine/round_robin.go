package engine

import (
	"errors"
	"fmt"
	"slices"
)

const maxPoolSize = 32

// roundRobin : poules (formats/round-robin.md).
type roundRobin struct {
	league
	config *RoundRobinConfig
	pools  [][]string
}

func (f *roundRobin) build(s *Stage) error {
	if len(s.matches) > 0 {
		return errors.New("les poules sont déjà générées")
	}
	if len(s.entries) < 2*f.config.Groups {
		return ErrNotEnoughEntries
	}
	pools := Serpentine(s.entries, f.config.Groups)
	if slices.ContainsFunc(pools, func(pool []string) bool { return len(pool) > maxPoolSize }) {
		return ErrInvalidConfig
	}
	f.pools = pools
	for g, pool := range pools {
		days := circleMethod(pool)
		if f.config.Legs == 2 {
			for _, day := range slices.Clone(days) {
				back := make([][2]string, len(day))
				for i, pair := range day {
					back[i] = [2]string{pair[1], pair[0]}
				}
				days = append(days, back)
			}
		}
		for d, pairs := range days {
			for i, pair := range pairs {
				s.add(&Match{
					Key: fmt.Sprintf("G%d-R%d-M%d", g+1, d+1, i+1), Kind: KindPool, Group: g + 1, Round: d + 1, Position: i + 1,
					BestOf: f.config.BestOf, Slots: direct(pair[0], pair[1]),
				})
			}
		}
	}
	return nil
}

// direct place des participants sans passer par une autre rencontre.
func direct(entries ...string) []Slot {
	slots := make([]Slot, len(entries))
	for i, entry := range entries {
		slots[i] = Slot{Source: Source{Type: FromEntry}, Entry: entry}
		if entry == Empty {
			slots[i].Source.Type = FromEmpty
		}
	}
	return slots
}

// circleMethod : le premier reste fixe, les autres tournent d'un cran par journée.
func circleMethod(pool []string) [][][2]string {
	circle := slices.Clone(pool)
	if len(circle)%2 == 1 {
		circle = append(circle, Empty)
	}
	size := len(circle)
	days := make([][][2]string, 0, size-1)
	for day := range size - 1 {
		var pairs [][2]string
		for i := range size / 2 {
			pair := [2]string{circle[i], circle[size-1-i]}
			if i == 0 && day%2 == 1 {
				pair[0], pair[1] = pair[1], pair[0]
			}
			if pair[0] != Empty && pair[1] != Empty {
				pairs = append(pairs, pair)
			}
		}
		days = append(days, pairs)
		circle = append([]string{circle[0], circle[size-1]}, circle[1:size-1]...)
	}
	return days
}

func (f *roundRobin) voids(s *Stage, m *Match) bool {
	return f.config.OnWithdrawal == "void_all" && slices.ContainsFunc(m.Slots, func(slot Slot) bool { return s.withdrawn[slot.Entry] != nil })
}

func (f *roundRobin) settle(s *Stage) error {
	for _, m := range s.matches {
		if err := s.settleDuel(m, true); err != nil {
			return err
		}
		if _, recorded := s.results[m.Key]; !recorded && f.voids(s, m) {
			m.reset(Cancelled)
		}
	}
	return nil
}

func (f *roundRobin) checkCorrection(*Stage, *Match) error { return nil }

func (f *roundRobin) complete(s *Stage) bool { return len(s.matches) > 0 && s.all(MatchState.over) }

func (f *roundRobin) standings(s *Stage) []Standing {
	standings := make([]Standing, len(f.pools))
	for g, pool := range f.pools {
		var counted []*Match
		for _, m := range s.matches {
			if m.Group == g+1 && !f.voids(s, m) {
				counted = append(counted, m)
			}
		}
		var last []string
		if f.config.OnWithdrawal == "void_all" {
			last = slices.DeleteFunc(slices.Clone(pool), func(entry string) bool { return s.withdrawn[entry] == nil })
		}
		rows := f.tally(pool, counted)
		order := append(f.order(s, without(pool, last), counted, rows), last...)
		standings[g] = Standing{Group: g + 1, Rows: numbered(rows, order)}
	}
	return standings
}

func (f *roundRobin) qualifiers(s *Stage, rule Rule) ([]string, error) {
	return s.selectFromStandings(rule)
}

func (f *roundRobin) statuses(s *Stage) map[string]EntryStatus { return s.allActive() }
