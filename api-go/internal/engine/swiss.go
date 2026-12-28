package engine

import (
	"cmp"
	"math/bits"
	"slices"
)

const (
	minSwiss = 4
	maxSwiss = 256
)

// swiss : ronde suisse, à nombre de tours fixe ou à seuils (formats/swiss.md).
type swiss struct {
	league
	config *SwissConfig
	rounds int
}

func newSwiss(c *SwissConfig, count int) (*swiss, error) {
	f := &swiss{config: c, league: league{points: c.Points, tieBreakers: c.TieBreakers, drawAllowed: c.WinsToAdvance == nil}}
	switch {
	case count < minSwiss:
		return nil, ErrNotEnoughEntries
	case count > maxSwiss:
		return nil, ErrInvalidConfig
	}
	f.rounds = DefaultSwissRounds(count)
	if c.Rounds != nil {
		f.rounds = *c.Rounds
	}
	if !f.thresholds() && (f.rounds < 1 || f.rounds > (count+1)/2) {
		return nil, ErrInvalidConfig
	}
	return f, nil
}

// DefaultSwissRounds : assez de tours pour qu'un seul participant puisse rester invaincu.
func DefaultSwissRounds(count int) int { return bits.Len(uint(max(count-1, 0))) }

func (f *swiss) thresholds() bool { return f.config.WinsToAdvance != nil }

func (f *swiss) settle(s *Stage) error {
	for _, m := range s.matches {
		if err := s.settleDuel(m, f.drawAllowed); err != nil {
			return err
		}
	}
	return nil
}

// checkCorrection : un résultat qui a servi à apparier le tour suivant est définitif (domain.md, § 5.5).
func (f *swiss) checkCorrection(s *Stage, m *Match) error {
	return require(m.Round == s.round(), ErrDownstreamStarted)
}

// opponents compte les rencontres jouées contre chaque adversaire.
func (f *swiss) opponents(s *Stage) map[string]map[string]int {
	met := make(map[string]map[string]int, len(s.entries))
	for _, entry := range s.entries {
		met[entry] = map[string]int{}
	}
	for _, m := range s.matches {
		if pair := m.Present(); m.State == Completed && len(pair) == 2 {
			met[pair[0]][pair[1]]++
			met[pair[1]][pair[0]]++
		}
	}
	return met
}

func (f *swiss) rows(s *Stage) map[string]*Row {
	rows := f.tally(s.entries, s.matches)
	for entry, opponents := range f.opponents(s) {
		for opponent, times := range opponents {
			rows[entry].Buchholz += times * rows[opponent].Points
		}
	}
	for entry, row := range rows {
		row.Status = f.status(s, entry, row)
	}
	return rows
}

func (f *swiss) status(s *Stage, entry string, row *Row) EntryStatus {
	switch {
	case s.withdrawn[entry] != nil:
		return Withdrawn
	case f.thresholds() && row.Wins >= *f.config.WinsToAdvance:
		return Advanced
	case f.thresholds() && row.Losses >= *f.config.LossesToEliminate:
		return Eliminated
	}
	return Active
}

func (f *swiss) running(s *Stage, rows map[string]*Row) []string {
	return slices.DeleteFunc(slices.Clone(s.entries), func(entry string) bool { return rows[entry].Status != Active })
}

func (f *swiss) complete(s *Stage) bool {
	if s.round() == 0 || !s.roundDone() {
		return false
	}
	return !f.thresholds() && s.round() >= f.rounds || len(f.running(s, f.rows(s))) == 0
}

func (f *swiss) build(s *Stage) error {
	if !s.roundDone() {
		return ErrRoundNotComplete
	}
	if f.complete(s) {
		return ErrStageComplete
	}
	rows := f.rows(s)
	order := f.running(s, rows)
	slices.SortFunc(order, func(a, b string) int {
		x, y := rows[a], rows[b]
		return cmp.Or(cmp.Compare(y.Points, x.Points), cmp.Compare(x.Losses, y.Losses),
			cmp.Compare(y.Buchholz, x.Buchholz), cmp.Compare(s.seeds[a], s.seeds[b]))
	})
	bye := ""
	if len(order)%2 == 1 {
		bye = exempted(s, order)
		order = without(order, []string{bye})
	}
	round := s.round() + 1
	var pairs [][2]string
	if round == 1 {
		pairs = f.firstRound(order)
	} else {
		met := f.opponents(s)
		pairs = swissPairs(order, packets(order, rows), func(a, b string) bool { return met[a][b] > 0 })
	}
	if bye != "" {
		pairs = append(pairs, [2]string{bye, Empty})
	}
	for i, pair := range pairs {
		s.add(&Match{
			Key: key("S", round, i+1), Kind: KindSwiss, Group: 1, Round: round, Position: i + 1,
			BestOf: f.bestOfFor(pair, rows), Slots: direct(pair[0], pair[1]),
		})
	}
	return nil
}

// exempted : le moins bien classé parmi ceux qui ont eu le moins de byes.
func exempted(s *Stage, order []string) string {
	byes := map[string]int{}
	for _, m := range s.matches {
		if m.Outcome == Bye {
			byes[m.Winner]++
		}
	}
	chosen := order[len(order)-1]
	for _, entry := range slices.Backward(order) {
		if byes[entry] < byes[chosen] {
			chosen = entry
		}
	}
	return chosen
}

func (f *swiss) firstRound(order []string) [][2]string {
	half := len(order) / 2
	pairs := make([][2]string, half)
	for i := range pairs {
		other := i + half
		if f.config.FirstRound == "fold" {
			other = len(order) - 1 - i
		}
		pairs[i] = [2]string{order[i], order[other]}
	}
	return pairs
}

// packets groupe par bilan ; le dernier d'un paquet impair passe en tête du suivant.
func packets(order []string, rows map[string]*Row) [][]string {
	var even [][]string
	var packet []string
	for i, entry := range order {
		packet = append(packet, entry)
		last := i == len(order)-1
		if !last && rows[entry].Points == rows[order[i+1]].Points && rows[entry].Losses == rows[order[i+1]].Losses {
			continue
		}
		carried := len(packet) % 2
		if full := packet[:len(packet)-carried]; len(full) > 0 {
			even = append(even, slices.Clone(full))
		}
		packet = slices.Clone(packet[len(packet)-carried:])
	}
	return even
}

func (f *swiss) bestOfFor(pair [2]string, rows map[string]*Row) int {
	if f.thresholds() {
		for _, entry := range pair {
			if row := rows[entry]; row != nil && (row.Wins == *f.config.WinsToAdvance-1 || row.Losses == *f.config.LossesToEliminate-1) {
				return *f.config.BestOfDecisive
			}
		}
	}
	return f.config.BestOf
}

func (f *swiss) standings(s *Stage) []Standing {
	rows := f.rows(s)
	var advanced, others []string
	for _, entry := range s.entries {
		if rows[entry].Status == Advanced {
			advanced = append(advanced, entry)
		} else {
			others = append(others, entry)
		}
	}
	order := append(f.order(s, advanced, s.matches, rows), f.order(s, others, s.matches, rows)...)
	return []Standing{{Group: 1, Rows: numbered(rows, order)}}
}

func (f *swiss) qualifiers(s *Stage, rule Rule) ([]string, error) {
	if !rule.AllAdvanced {
		return s.selectFromStandings(rule)
	}
	if !f.thresholds() {
		return nil, ErrInvalidConfig
	}
	return entriesOf(slices.DeleteFunc(f.standings(s)[0].Rows, func(row Row) bool { return row.Status != Advanced })), nil
}

func (f *swiss) statuses(s *Stage) map[string]EntryStatus {
	statuses := make(map[string]EntryStatus, len(s.entries))
	for entry, row := range f.rows(s) {
		statuses[entry] = row.Status
	}
	return statuses
}
