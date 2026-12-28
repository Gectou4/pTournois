package engine

import "slices"

// league est la part commune aux étapes en duels où chacun marque des points : poules et suisse.
type league struct {
	points      Points
	tieBreakers []Criterion
	drawAllowed bool
}

func (l league) checkResult(s *Stage, m *Match, r Result) error {
	_, err := ScoreOf(s.ruleset, m.BestOf, r, l.drawAllowed)
	return err
}

// tally additionne les rencontres terminées de ces participants.
func (l league) tally(entries []string, matches []*Match) map[string]*Row {
	rows := make(map[string]*Row, len(entries))
	for _, entry := range entries {
		rows[entry] = &Row{Entry: entry}
	}
	for _, m := range matches {
		if m.State != Completed {
			continue
		}
		for i, slot := range m.Slots {
			row := rows[slot.Entry]
			if row == nil {
				continue
			}
			if m.Outcome == Bye {
				row.Wins++
				row.Points += l.points.Win
				continue
			}
			row.Played++
			row.GameDiff += m.gameDiff[i]
			row.ScoreDiff += m.totals[i] - m.totals[1-i]
			row.ScoreFor += m.totals[i]
			switch {
			case m.Winner == slot.Entry:
				row.Wins++
				row.Points += l.points.Win
			case m.Winner == "":
				row.Draws++
				row.Points += l.points.Draw
			default:
				row.Losses++
				if m.Outcome == Played {
					row.Points += l.points.Loss
				} else {
					row.Points += l.points.Forfeit
				}
			}
		}
	}
	return rows
}

func (l league) order(s *Stage, entries []string, matches []*Match, rows map[string]*Row) []string {
	r := ranking{
		seed: func(entry string) int { return s.seeds[entry] },
		value: func(entry string, criterion Criterion) []int {
			row := rows[entry]
			switch criterion {
			case CritPoints:
				return []int{row.Points}
			case CritGameDiff:
				return []int{row.GameDiff}
			case CritScoreDiff:
				return []int{row.ScoreDiff}
			case CritScoreFor:
				return []int{row.ScoreFor}
			case CritWins:
				return []int{row.Wins}
			case CritLosses:
				return []int{-row.Losses}
			case CritBuchholz:
				return []int{row.Buchholz}
			}
			return nil
		},
		headToHead: func(block []string) map[string]int { return l.headToHead(block, matches) },
	}
	return r.order(entries, l.tieBreakers)
}

func (l league) headToHead(block []string, matches []*Match) map[string]int {
	member := make(map[string]bool, len(block))
	for _, entry := range block {
		member[entry] = true
	}
	var inside []*Match
	pairs := map[[2]string]bool{}
	for _, m := range matches {
		a, b := m.Slots[0].Entry, m.Slots[1].Entry
		if m.State == Completed && member[a] && member[b] {
			inside = append(inside, m)
			pairs[[2]string{min(a, b), max(a, b)}] = true
		}
	}
	if len(pairs) < len(block)*(len(block)-1)/2 {
		return nil
	}
	points := make(map[string]int, len(block))
	for entry, row := range l.tally(block, inside) {
		points[entry] = row.Points
	}
	return points
}

func byPoints(r Row) int    { return r.Points }
func byGameDiff(r Row) int  { return r.GameDiff }
func byScoreDiff(r Row) int { return r.ScoreDiff }
func byWins(r Row) int      { return r.Wins }

func (s *Stage) selectFromStandings(rule Rule) ([]string, error) {
	groups := s.Standings()
	for i := range groups {
		groups[i].Rows = s.remaining(groups[i].Rows)
	}
	return rule.selectFrom(groups, byPoints, byGameDiff, byScoreDiff)
}

func (s *Stage) allActive() map[string]EntryStatus {
	statuses := make(map[string]EntryStatus, len(s.entries))
	for _, entry := range s.entries {
		statuses[entry] = Active
	}
	return statuses
}

func numbered(rows map[string]*Row, order []string) []Row {
	lines := make([]Row, len(order))
	for i, entry := range order {
		lines[i] = *rows[entry]
		lines[i].Rank = i + 1
	}
	return lines
}

func without(entries, removed []string) []string {
	return slices.DeleteFunc(slices.Clone(entries), func(entry string) bool { return slices.Contains(removed, entry) })
}
