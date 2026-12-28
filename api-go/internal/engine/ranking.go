package engine

import (
	"cmp"
	"slices"
)

// ranking ordonne des participants critère par critère (formats/README.md, § 4).
type ranking struct {
	value func(entry string, criterion Criterion) []int // plus grand = meilleur
	seed  func(entry string) int                        // plus petit = meilleur
	// headToHead rend nil si des membres du bloc ne se sont pas rencontrés.
	headToHead func(block []string) map[string]int
}

func (r ranking) order(entries []string, criteria []Criterion) []string {
	entries = slices.Clone(entries)
	if len(entries) < 2 {
		return entries
	}
	if len(criteria) == 0 {
		slices.SortFunc(entries, func(a, b string) int { return cmp.Compare(r.seed(a), r.seed(b)) })
		return entries
	}
	value := func(entry string) []int { return r.value(entry, criteria[0]) }
	direct := criteria[0] == CritHeadToHead
	if direct {
		points := r.headToHead(entries)
		if points == nil {
			return r.order(entries, criteria[1:])
		}
		value = func(entry string) []int { return []int{points[entry]} }
	}
	slices.SortStableFunc(entries, func(a, b string) int { return slices.Compare(value(b), value(a)) })
	var blocks [][]string
	for i, entry := range entries {
		if i == 0 || slices.Compare(value(entry), value(entries[i-1])) != 0 {
			blocks = append(blocks, nil)
		}
		blocks[len(blocks)-1] = append(blocks[len(blocks)-1], entry)
	}
	following := criteria[1:]
	if direct && len(blocks) > 1 {
		// La confrontation directe se recalcule dans chaque sous-bloc tant qu'elle sépare.
		following = criteria
	}
	ordered := make([]string, 0, len(entries))
	for _, block := range blocks {
		ordered = append(ordered, r.order(block, following)...)
	}
	return ordered
}

// Rule est la règle de qualification vers l'étape suivante.
type Rule struct {
	PerGroup       int  `json:"per_group"`
	BestNext       int  `json:"best_next"`
	AvoidSameGroup bool `json:"avoid_same_group"`
	AllAdvanced    bool `json:"all_advanced"`
}

// ratio est une statistique comparée par match joué, en entiers.
type ratio func(Row) int

func compareRatio(a, b Row, stat ratio) int {
	return cmp.Compare(stat(a)*max(b.Played, 1), stat(b)*max(a.Played, 1))
}

// selectFrom applique la règle à des groupes déjà classés, sans participant retiré.
func (rule Rule) selectFrom(groups []Standing, ratios ...ratio) ([]string, error) {
	if rule.PerGroup < 0 || rule.BestNext < 0 || rule.BestNext > len(groups) {
		return nil, ErrInvalidConfig
	}
	level := func(rank int) []Qualified {
		type line struct {
			group int
			row   Row
		}
		var lines []line
		for _, group := range groups {
			if len(group.Rows) >= rank {
				lines = append(lines, line{group.Group, group.Rows[rank-1]})
			}
		}
		slices.SortFunc(lines, func(a, b line) int {
			for _, stat := range ratios {
				if order := compareRatio(b.row, a.row, stat); order != 0 {
					return order
				}
			}
			return cmp.Compare(a.group, b.group)
		})
		seeds := make([]Qualified, len(lines))
		for i, l := range lines {
			seeds[i] = Qualified{Group: l.group, Rank: rank, Entry: l.row.Entry}
		}
		return seeds
	}
	var chosen []Qualified
	for rank := 1; rank <= rule.PerGroup; rank++ {
		chosen = append(chosen, level(rank)...)
	}
	next := level(rule.PerGroup + 1)
	chosen = append(chosen, next[:min(rule.BestNext, len(next))]...)
	if rule.AvoidSameGroup {
		chosen = SeparateGroups(chosen)
	}
	entries := make([]string, len(chosen))
	for i, seed := range chosen {
		entries[i] = seed.Entry
	}
	return entries, nil
}
