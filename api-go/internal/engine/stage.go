package engine

import (
	"errors"
	"fmt"
	"maps"
	"slices"
)

// Stage est une étape en cours : ses participants par seed, ses rencontres et le journal des résultats.
// Le format en fixe les règles.
type Stage struct {
	entries   []string
	seeds     map[string]int
	ruleset   Ruleset
	matches   []*Match // dans l'ordre de génération, sources d'abord
	byKey     map[string]*Match
	results   map[string]Result
	withdrawn map[string]map[string]bool // par participant retiré, rencontres acquises à son retrait
	format    format
}

// format est la part propre à chaque type d'étape.
type format interface {
	build(*Stage) error  // ajoute les rencontres suivantes
	settle(*Stage) error // recalcule toutes les rencontres à partir du journal
	checkResult(*Stage, *Match, Result) error
	checkCorrection(*Stage, *Match) error
	complete(*Stage) bool
	standings(*Stage) []Standing
	qualifiers(*Stage, Rule) ([]string, error)
	statuses(*Stage) map[string]EntryStatus // sans tenir compte des retraits
}

// NewStage prépare une étape sans rencontre. Un ladder se crée avec NewLadder.
func NewStage(kind StageType, config []byte, entries []string, ruleset Ruleset) (*Stage, error) {
	parsed, err := ParseConfig(kind, config, ruleset)
	if err != nil {
		return nil, err
	}
	s := &Stage{
		entries: slices.Clone(entries), seeds: make(map[string]int, len(entries)), ruleset: ruleset,
		byKey: map[string]*Match{}, results: map[string]Result{}, withdrawn: map[string]map[string]bool{},
	}
	for i, entry := range entries {
		if entry == "" || entry == Empty || s.seeds[entry] != 0 {
			return nil, fmt.Errorf("participant vide ou en double : %q", entry)
		}
		s.seeds[entry] = i + 1
	}
	switch c := parsed.(type) {
	case *RoundRobinConfig:
		s.format = &roundRobin{config: c, league: league{points: c.Points, tieBreakers: c.TieBreakers, drawAllowed: true}}
	case *SingleEliminationConfig:
		s.format = newSingle(c)
	case *DoubleEliminationConfig:
		s.format = newDouble(c)
	case *SwissConfig:
		s.format, err = newSwiss(c, len(entries))
	case *FFAConfig:
		s.format, err = newFFA(c, len(entries))
	default:
		return nil, fmt.Errorf("le format %q n'a pas de rencontres à générer", kind)
	}
	if err != nil {
		return nil, err
	}
	return s, nil
}

// Generate crée les rencontres : toutes en poules et en arbre, celles du tour suivant en suisse et en FFA.
func (s *Stage) Generate() ([]Match, error) {
	known := len(s.matches)
	if _, err := s.change(func() error { return s.format.build(s) }); err != nil {
		return nil, err
	}
	return copies(s.matches[known:]), nil
}

// Record enregistre un résultat, ou corrige celui d'une rencontre terminée. Rend les rencontres modifiées.
func (s *Stage) Record(key string, result Result) ([]Match, error) {
	return s.change(func() error {
		match := s.byKey[key]
		_, corrects := s.results[key]
		if match == nil || !corrects && match.State != Ready {
			return ErrMatchNotReady
		}
		if err := s.format.checkResult(s, match, result); err != nil {
			return err
		}
		if corrects {
			if err := s.format.checkCorrection(s, match); err != nil {
				return err
			}
		}
		s.results[key] = result
		return nil
	})
}

// Withdraw retire un participant : les rencontres déjà terminées restent acquises.
func (s *Stage) Withdraw(entry string) ([]Match, error) {
	return s.change(func() error {
		if s.seeds[entry] == 0 || s.withdrawn[entry] != nil {
			return ErrInvalidResult
		}
		acquired := map[string]bool{}
		for _, match := range s.matches {
			if match.State.over() {
				acquired[match.Key] = true
			}
		}
		s.withdrawn[entry] = acquired
		return nil
	})
}

// Reopen efface le résultat d'une rencontre, dans les mêmes limites qu'une correction.
func (s *Stage) Reopen(key string) ([]Match, error) {
	return s.change(func() error {
		match := s.byKey[key]
		if _, recorded := s.results[key]; match == nil || !recorded {
			return ErrMatchNotReady
		}
		if err := s.format.checkCorrection(s, match); err != nil {
			return err
		}
		delete(s.results, key)
		// Une rencontre rouverte n'est plus acquise pour qui s'est retiré depuis.
		for _, acquired := range s.withdrawn {
			delete(acquired, key)
		}
		return nil
	})
}

// Reinstate annule un retrait, si ses forfaits n'ont pas encore servi.
func (s *Stage) Reinstate(entry string) ([]Match, error) {
	return s.change(func() error {
		if s.withdrawn[entry] == nil {
			return ErrInvalidResult
		}
		for _, match := range s.matches {
			if match.State.over() && match.involves(entry) && s.gone(entry, match) {
				if err := s.format.checkCorrection(s, match); err != nil {
					return err
				}
			}
		}
		delete(s.withdrawn, entry)
		return nil
	})
}

func (s *Stage) Complete() bool        { return s.format.complete(s) }
func (s *Stage) Standings() []Standing { return s.format.standings(s) }

// Qualifiers donne les qualifiés, dans l'ordre des seeds de l'étape suivante.
func (s *Stage) Qualifiers(rule Rule) ([]string, error) {
	if !s.Complete() {
		return nil, ErrStageNotComplete
	}
	return s.format.qualifiers(s, rule)
}

// Statuses donne l'état de chaque participant dans l'étape.
func (s *Stage) Statuses() map[string]EntryStatus {
	statuses := s.format.statuses(s)
	for entry := range s.withdrawn {
		statuses[entry] = Withdrawn
	}
	return statuses
}

func (s *Stage) Matches() []Match { return copies(s.matches) }

// Dependents donne les rencontres alimentées par celle-ci, même indirectement.
func (s *Stage) Dependents(key string) []string {
	reached := map[string]bool{key: true}
	var dependents []string
	for _, match := range s.matches {
		if slices.ContainsFunc(match.Slots, func(slot Slot) bool { return reached[slot.Source.Match] }) {
			reached[match.Key] = true
			dependents = append(dependents, match.Key)
		}
	}
	return dependents
}

// AutoForfeit dit si ce participant perd, ou perdrait, cette rencontre à cause de son retrait.
func (s *Stage) AutoForfeit(entry, key string) bool {
	match := s.byKey[key]
	return match != nil && (match.State == Completed || match.State == Ready) && s.gone(entry, match)
}

// Result rend le résultat enregistré ; un bye ou un forfait dû à un retrait n'en est pas un.
func (s *Stage) Result(key string) (Result, bool) {
	result, ok := s.results[key]
	return result, ok
}

func (s *Stage) Snapshot() Snapshot {
	snapshot := Snapshot{Results: maps.Clone(s.results), Withdrawn: map[string][]string{}, Pools: s.Pools()}
	for _, match := range s.matches {
		snapshot.Matches = append(snapshot.Matches, *match.blueprint())
	}
	for entry, acquired := range s.withdrawn {
		snapshot.Withdrawn[entry] = slices.Sorted(maps.Keys(acquired))
	}
	return snapshot
}

// Pools donne la composition des poules, par seed ; nil pour les autres formats.
func (s *Stage) Pools() [][]string {
	if f, ok := s.format.(*roundRobin); ok {
		return f.pools
	}
	return nil
}

// Restore remplace l'état par celui de l'instantané, sans rien régénérer.
func (s *Stage) Restore(snapshot Snapshot) error {
	_, err := s.change(func() error {
		s.matches, s.byKey = nil, map[string]*Match{}
		ordered, err := sourcesFirst(snapshot.Matches)
		if err != nil {
			return err
		}
		for _, match := range ordered {
			for _, slot := range match.Slots {
				if slot.present() && s.seeds[slot.Entry] == 0 {
					return fmt.Errorf("la rencontre %s désigne un participant étranger à l'étape", match.Key)
				}
			}
			s.add(match)
		}
		s.results = maps.Clone(snapshot.Results)
		if s.results == nil {
			s.results = map[string]Result{}
		}
		s.withdrawn = map[string]map[string]bool{}
		for entry, keys := range snapshot.Withdrawn {
			s.withdrawn[entry] = map[string]bool{}
			for _, key := range keys {
				s.withdrawn[entry][key] = true
			}
		}
		if f, ok := s.format.(*roundRobin); ok {
			f.pools = snapshot.Pools
		}
		return nil
	})
	return err
}

// sourcesFirst place chaque rencontre après celles qui l'alimentent, sans changer l'ordre reçu quand il convient.
func sourcesFirst(matches []Match) ([]*Match, error) {
	byKey := make(map[string]*Match, len(matches))
	for i := range matches {
		byKey[matches[i].Key] = matches[i].blueprint()
	}
	const visiting, done = 1, 2
	marks := map[string]int{}
	sorted := make([]*Match, 0, len(matches))
	var visit func(string) error
	visit = func(key string) error {
		if marks[key] == done {
			return nil
		}
		match := byKey[key]
		if match == nil || marks[key] == visiting {
			return fmt.Errorf("source inconnue ou cyclique : %s", key)
		}
		marks[key] = visiting
		for _, slot := range match.Slots {
			if slot.Source.Match != "" {
				if err := visit(slot.Source.Match); err != nil {
					return err
				}
			}
		}
		marks[key] = done
		sorted = append(sorted, match)
		return nil
	}
	for i := range matches {
		if err := visit(matches[i].Key); err != nil {
			return nil, err
		}
	}
	return sorted, nil
}

// change applique une modification en entier ou pas du tout, puis rend les rencontres modifiées.
func (s *Stage) change(apply func() error) ([]Match, error) {
	before, results, withdrawn := s.matches, s.results, s.withdrawn
	s.matches = make([]*Match, len(before))
	s.byKey = make(map[string]*Match, len(before))
	for i, match := range before {
		s.matches[i] = match.clone()
		s.byKey[match.Key] = s.matches[i]
	}
	s.results = maps.Clone(results)
	s.withdrawn = make(map[string]map[string]bool, len(withdrawn))
	for entry, acquired := range withdrawn {
		s.withdrawn[entry] = maps.Clone(acquired)
	}

	err := apply()
	if err == nil {
		err = s.format.settle(s)
	}
	old := make(map[string]*Match, len(before))
	for _, match := range before {
		old[match.Key] = match
	}
	if err != nil {
		s.matches, s.byKey, s.results, s.withdrawn = before, old, results, withdrawn
		// Les calculs annexes du format suivent l'état rétabli, qui était valide.
		return nil, errors.Join(err, s.format.settle(s))
	}
	var changed []*Match
	for _, match := range s.matches {
		if previous := old[match.Key]; previous == nil || !match.sameAs(previous) {
			changed = append(changed, match)
		}
	}
	return copies(changed), nil
}

func (s *Stage) add(match *Match) {
	s.matches = append(s.matches, match)
	s.byKey[match.Key] = match
}

// gone : le participant s'est retiré avant la fin de cette rencontre.
func (s *Stage) gone(entry string, match *Match) bool {
	acquired, withdrawn := s.withdrawn[entry]
	return withdrawn && !acquired[match.Key]
}

func (s *Stage) remaining(rows []Row) []Row {
	return slices.DeleteFunc(slices.Clone(rows), func(row Row) bool { return s.withdrawn[row.Entry] != nil })
}

func (s *Stage) round() int {
	if len(s.matches) == 0 {
		return 0
	}
	return s.matches[len(s.matches)-1].Round
}

func (s *Stage) all(state func(MatchState) bool) bool {
	return !slices.ContainsFunc(s.matches, func(m *Match) bool { return !state(m.State) })
}

func (s *Stage) roundDone() bool {
	return s.all(func(state MatchState) bool { return state == Completed })
}

// settleDuel calcule l'état d'un duel à partir de ses places, des retraits et du journal.
func (s *Stage) settleDuel(m *Match, drawAllowed bool) error {
	m.reset(Pending)
	if len(m.Slots) != 2 {
		return fmt.Errorf("la rencontre %s n'est pas un duel", m.Key)
	}
	a, b := m.Slots[0], m.Slots[1]
	switch {
	case a.Entry == "" || b.Entry == "":
		return nil
	case a.empty() && b.empty():
		m.State, m.Winner, m.Loser = Cancelled, Empty, Empty
		return nil
	case a.empty() || b.empty():
		present := a.Entry
		if a.empty() {
			present = b.Entry
		}
		m.State, m.Outcome, m.Winner, m.Loser = Completed, Bye, present, Empty
		if s.gone(present, m) {
			m.Outcome, m.Winner = DoubleForfeit, Empty
		}
		return nil
	}
	result, recorded := s.results[m.Key]
	if !recorded {
		for i, slot := range m.Slots {
			if s.gone(slot.Entry, m) {
				result.Forfeits = append(result.Forfeits, i+1)
			}
		}
		if result.Forfeits == nil {
			m.State = Ready
			return nil
		}
	}
	score, err := ScoreOf(s.ruleset, m.BestOf, result, drawAllowed)
	if err != nil {
		return err
	}
	m.State, m.Outcome, m.gameDiff, m.totals = Completed, score.Outcome, score.gameDiff, score.totals
	m.Slots[0].Score, m.Slots[1].Score = ptr(score.Score[0]), ptr(score.Score[1])
	switch {
	case score.Winner >= 0:
		m.Winner, m.Loser = m.Slots[score.Winner].Entry, m.Slots[1-score.Winner].Entry
	case score.Outcome == DoubleForfeit:
		m.Winner, m.Loser = Empty, Empty
	}
	return nil
}

func copies(matches []*Match) []Match {
	list := make([]Match, len(matches))
	for i, match := range matches {
		list[i] = *match.clone()
	}
	return list
}
