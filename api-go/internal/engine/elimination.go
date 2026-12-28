package engine

import (
	"cmp"
	"errors"
	"fmt"
	"math/bits"
	"slices"
)

// elimination : arbres à simple et à double élimination. La variante crée les rencontres
// propres à chacun et dit quand un perdant sort.
type elimination struct {
	variant   bracket
	bestOf    int
	overrides []BestOfOverride
	stopAt    int
	minimum   int
	maximum   int
	size      int // effectif minimal de l'arbre
	rounds    int // tours de l'arbre complet, même si l'étape s'arrête avant
}

type bracket interface {
	buildRest(s *Stage, f *elimination, size, rounds int) error
	afterSettle(*Stage)
	isFinal(*elimination, *Match) bool
	// exitLevel donne le palier du perdant, plus grand s'il sort plus tard ; faux s'il n'est pas éliminé.
	exitLevel(*Stage, *elimination, *Match) (int, bool)
}

func newSingle(c *SingleEliminationConfig) *elimination {
	return &elimination{variant: single{thirdPlace: c.ThirdPlace}, bestOf: c.BestOf, overrides: c.Overrides, stopAt: c.StopAt, minimum: 2, maximum: 256, size: 2}
}

func newDouble(c *DoubleEliminationConfig) *elimination {
	return &elimination{variant: double{from: c.LosersFromRound, reset: c.GrandFinal == "reset"}, bestOf: c.BestOf, overrides: c.Overrides, stopAt: 1, minimum: 3, maximum: 128, size: 4}
}

func log2(power int) int { return bits.Len(uint(power)) - 1 }

func seedSource(seed int) Source       { return Source{Type: FromSeed, Seed: seed} }
func winnerSource(match string) Source { return Source{Type: FromWinner, Match: match} }
func loserSource(match string) Source  { return Source{Type: FromLoser, Match: match} }

func key(prefix string, round, position int) string {
	return fmt.Sprintf("%s-R%d-M%d", prefix, round, position)
}

func (f *elimination) build(s *Stage) error {
	if len(s.matches) > 0 {
		return errors.New("l'arbre est déjà généré")
	}
	switch {
	case len(s.entries) < f.minimum:
		return ErrNotEnoughEntries
	case len(s.entries) > f.maximum:
		return ErrInvalidConfig
	}
	size := bracketSize(len(s.entries), f.size)
	if f.stopAt < 1 || f.stopAt >= size || f.stopAt&(f.stopAt-1) != 0 {
		return ErrInvalidConfig
	}
	rounds, order := log2(size), BracketOrder(size)
	for round := 1; round <= rounds-log2(f.stopAt); round++ {
		for position := 1; position <= size>>round; position++ {
			a, b := winnerSource(key("W", round-1, 2*position-1)), winnerSource(key("W", round-1, 2*position))
			if round == 1 {
				a, b = seedSource(order[2*position-2]), seedSource(order[2*position-1])
			}
			if err := f.addDuel(s, "W", KindWinners, round, position, rounds, a, b); err != nil {
				return err
			}
		}
	}
	return f.variant.buildRest(s, f, size, rounds)
}

func (f *elimination) addDuel(s *Stage, prefix string, kind GroupKind, round, position, lastRound int, a, b Source) error {
	bestOf := f.bestOfFor(kind, lastRound-round+1)
	if s.ruleset.Decision == ByGames && bestOf%2 == 0 {
		return ErrInvalidConfig
	}
	s.add(&Match{
		Key: key(prefix, round, position), Kind: kind, Group: 1, Round: round, Position: position,
		BestOf: bestOf, Slots: []Slot{{Source: a}, {Source: b}},
	})
	return nil
}

func (f *elimination) bestOfFor(kind GroupKind, roundsFromEnd int) int {
	for _, override := range f.overrides {
		if override.Bracket == kind && (override.RoundsFromEnd == nil || *override.RoundsFromEnd == roundsFromEnd) {
			return override.BestOf
		}
	}
	return f.bestOf
}

func (f *elimination) settle(s *Stage) error {
	last := 0
	// Les rencontres suivent leurs sources : un seul passage suffit.
	for _, m := range s.matches {
		if m.Kind == KindWinners {
			last = max(last, m.Round)
		}
		for i := range m.Slots {
			slot := &m.Slots[i]
			switch slot.Source.Type {
			case FromSeed:
				slot.Entry = Empty
				if seed := slot.Source.Seed; seed >= 1 && seed <= len(s.entries) {
					slot.Entry = s.entries[seed-1]
				}
			case FromWinner, FromLoser:
				source := s.byKey[slot.Source.Match]
				if source == nil {
					return fmt.Errorf("source inconnue : %s", slot.Source.Match)
				}
				slot.Entry = source.Winner
				if slot.Source.Type == FromLoser {
					slot.Entry = source.Loser
				}
			}
		}
		if err := s.settleDuel(m, false); err != nil {
			return err
		}
	}
	f.rounds = last + log2(f.stopAt)
	f.variant.afterSettle(s)
	return nil
}

func (f *elimination) checkResult(s *Stage, m *Match, r Result) error {
	_, err := ScoreOf(s.ruleset, m.BestOf, r, false)
	return err
}

func (f *elimination) checkCorrection(s *Stage, m *Match) error {
	for _, dependent := range s.Dependents(m.Key) {
		if _, recorded := s.results[dependent]; recorded {
			return ErrDownstreamStarted
		}
	}
	return nil
}

func (f *elimination) complete(s *Stage) bool { return len(s.matches) > 0 && s.all(MatchState.over) }

// tiers donne les participants par palier, du meilleur au moins bon.
func (f *elimination) tiers(s *Stage) [][]string {
	const alive = 1 << 30
	level := make(map[string]int, len(s.entries))
	for _, entry := range s.entries {
		level[entry] = alive
	}
	for _, m := range s.matches {
		if m.State != Completed {
			continue
		}
		losers := []string{m.Loser}
		if m.Outcome == DoubleForfeit {
			losers = m.Present()
		} else if m.Loser == Empty {
			losers = nil
		}
		exit, out := f.variant.exitLevel(s, f, m)
		exit *= 10 // le dernier chiffre sépare le vainqueur et le perdant de la petite finale
		if m.Kind == KindThirdPlace {
			exit, out = 10*(f.rounds-1), true
			if m.Outcome != DoubleForfeit {
				level[m.Winner] = exit + 2
				exit++
			}
		}
		if out {
			for _, entry := range losers {
				level[entry] = exit
			}
		}
	}
	ordered := slices.Clone(s.entries)
	slices.SortStableFunc(ordered, func(a, b string) int { return cmp.Compare(level[b], level[a]) })
	var tiers [][]string
	for i, entry := range ordered {
		if i == 0 || level[entry] != level[ordered[i-1]] {
			tiers = append(tiers, nil)
		}
		tiers[len(tiers)-1] = append(tiers[len(tiers)-1], entry)
	}
	return tiers
}

func (f *elimination) standings(s *Stage) []Standing {
	finalWithoutWinner := f.complete(s) && slices.ContainsFunc(s.matches, func(m *Match) bool {
		return m.Outcome == DoubleForfeit && f.variant.isFinal(f, m)
	})
	var rows []Row
	for i, tier := range f.tiers(s) {
		start := len(rows) + 1
		place := Placement{start, start + len(tier) - 1}
		if i == 0 && finalWithoutWinner {
			place = Placement{2, 2}
		}
		for offset, entry := range tier {
			rows = append(rows, Row{Rank: start + offset, Entry: entry, Placement: ptr(place)})
		}
	}
	return []Standing{{Group: 1, Rows: rows}}
}

// qualifiers refuse un nombre qui coupe un palier ; un participant retiré n'est pas remplacé.
func (f *elimination) qualifiers(s *Stage, rule Rule) ([]string, error) {
	total := 0
	for _, tier := range f.tiers(s) {
		total += len(tier)
		if total >= rule.PerGroup {
			break
		}
	}
	if total != rule.PerGroup {
		return nil, ErrInvalidConfig
	}
	return entriesOf(s.remaining(f.standings(s)[0].Rows[:total])), nil
}

// statuses : éliminé après une défaite qui fait sortir, sauf s'il reste une rencontre à jouer.
func (f *elimination) statuses(s *Stage) map[string]EntryStatus {
	statuses := s.allActive()
	for _, m := range s.matches {
		if m.State != Completed {
			continue
		}
		losers := []string{m.Loser}
		if m.Outcome == DoubleForfeit {
			losers = m.Present()
		}
		_, out := f.variant.exitLevel(s, f, m)
		for _, entry := range losers {
			if entry != Empty && (out || m.Kind == KindThirdPlace) {
				statuses[entry] = Eliminated
			}
		}
	}
	return statuses
}

func entriesOf(rows []Row) []string {
	entries := make([]string, len(rows))
	for i, row := range rows {
		entries[i] = row.Entry
	}
	return entries
}

type single struct{ thirdPlace bool }

func (v single) buildRest(s *Stage, f *elimination, _, rounds int) error {
	if !v.thirdPlace {
		return nil
	}
	if len(s.entries) < 4 || f.stopAt != 1 {
		return ErrInvalidConfig
	}
	return f.addDuel(s, "P", KindThirdPlace, 1, 1, 1, loserSource(key("W", rounds-1, 1)), loserSource(key("W", rounds-1, 2)))
}

func (single) afterSettle(*Stage) {}

func (single) isFinal(f *elimination, m *Match) bool {
	return m.Kind == KindWinners && m.Round == f.rounds
}

func (v single) exitLevel(_ *Stage, f *elimination, m *Match) (int, bool) {
	if m.Kind == KindThirdPlace {
		return 0, false
	}
	playsForThird := v.thirdPlace && m.Round == f.rounds-1 && m.Outcome != DoubleForfeit
	return m.Round, !playsForThird
}

type double struct {
	from  int // premier tour dont les perdants sont repêchés
	reset bool
}

const (
	grandFinal = "F-R1-M1"
	finalReset = "F-R2-M1"
)

// arrival : place d'arrivée du perdant de la rencontre i d'un tour de count rencontres (ADR 0003).
func arrival(step, i, count int) int {
	if count == 1 {
		return 1
	}
	half := count / 2
	first := i <= half
	switch step % 4 {
	case 0:
		return i
	case 1:
		return count + 1 - i
	case 2:
		if first {
			return i + half
		}
		return i - half
	}
	if first {
		return half + 1 - i
	}
	return 3*half + 1 - i
}

func (v double) buildRest(s *Stage, f *elimination, size, rounds int) error {
	if v.from < 1 || v.from > rounds-1 {
		return ErrInvalidConfig
	}
	last := 2 * (rounds - v.from)
	add := func(round, position int, a, b Source) error {
		return f.addDuel(s, "L", KindLosers, round, position, last, a, b)
	}
	previous := func(round, position int) Source { return winnerSource(key("L", round, position)) }
	for step := 0; step <= rounds-v.from; step++ {
		count := size >> (v.from + step)
		arrivals := make([]Source, count+1)
		for i := 1; i <= count; i++ {
			arrivals[arrival(step, i, count)] = loserSource(key("W", v.from+step, i))
		}
		if step == 0 {
			for m := 1; m <= count/2; m++ {
				if err := add(1, m, arrivals[2*m-1], arrivals[2*m]); err != nil {
					return err
				}
			}
			continue
		}
		for m := 1; step > 1 && m <= count; m++ {
			if err := add(2*step-1, m, previous(2*step-2, 2*m-1), previous(2*step-2, 2*m)); err != nil {
				return err
			}
		}
		for m := 1; m <= count; m++ {
			if err := add(2*step, m, arrivals[m], previous(2*step-1, m)); err != nil {
				return err
			}
		}
	}
	finals := 1
	if v.reset {
		finals = 2
	}
	err := f.addDuel(s, "F", KindFinal, 1, 1, finals, winnerSource(key("W", rounds, 1)), previous(last, 1))
	if err == nil && v.reset {
		err = f.addDuel(s, "F", KindFinal, 2, 1, finals, loserSource(grandFinal), winnerSource(grandFinal))
	}
	return err
}

// afterSettle annule la seconde finale quand la première a suffi.
func (double) afterSettle(s *Stage) {
	first, second := s.byKey[grandFinal], s.byKey[finalReset]
	if first == nil || second == nil || !first.State.over() {
		return
	}
	contested := (first.Outcome == Played || first.Outcome == Forfeit) && first.Winner != first.Slots[0].Entry
	if !contested {
		second.reset(Cancelled)
		for i := range second.Slots {
			second.Slots[i].Entry = Empty
		}
	}
}

func (double) isFinal(_ *elimination, m *Match) bool { return m.Kind == KindFinal }

func (v double) exitLevel(s *Stage, _ *elimination, m *Match) (int, bool) {
	switch {
	case m.Kind == KindFinal:
		second := s.byKey[finalReset]
		return 1000, m.Round != 1 || second == nil || second.State == Cancelled
	case m.Kind == KindLosers:
		return 100 + m.Round, true
	case m.Round < v.from:
		return m.Round, true
	case m.Outcome == DoubleForfeit:
		// Les deux auraient rejoint le loser bracket à ce tour.
		return 100 + max(1, 2*(m.Round-v.from)), true
	}
	return 0, false
}
