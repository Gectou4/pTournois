package engine

import (
	"cmp"
	"slices"
)

// Score est l'issue d'un duel calculée à partir de ses manches (domain.md, § 3).
type Score struct {
	Outcome Outcome
	Score   [2]int
	Winner  int // place 0 ou 1 ; -1 : aucun vainqueur

	gameDiff [2]int
	totals   [2]int // sommes signées : plus grand = meilleur
}

// ScoreOf calcule l'issue d'un duel, ou refuse un résultat incohérent.
func ScoreOf(ruleset Ruleset, bestOf int, result Result, drawAllowed bool) (Score, error) {
	need := bestOf
	if bestOf%2 == 1 {
		need = bestOf/2 + 1
	}
	if result.Games == nil {
		return forfeitScore(result.Forfeits, need)
	}

	sign := 1
	if ruleset.Unit.lowestWins() {
		sign = -1
	}
	earlyStop := ruleset.Decision == ByGames && bestOf%2 == 1
	var won, total [2]int
	for i, game := range result.Games {
		if len(game) != 2 || game[0] == nil || game[1] == nil {
			return Score{}, ErrInvalidResult
		}
		a, b := sign**game[0], sign**game[1]
		if earlyStop {
			if max(won[0], won[1]) >= need || a == b {
				return Score{}, ErrInvalidResult
			}
		} else if i >= bestOf && (drawAllowed || winnerOf(ruleset.Decision, won, total) >= 0) {
			// Manche décisive : seulement si l'égalité est interdite et persiste.
			return Score{}, ErrInvalidResult
		}
		total[0] += a
		total[1] += b
		if a > b {
			won[0]++
		} else if b > a {
			won[1]++
		}
	}
	if earlyStop && max(won[0], won[1]) != need || !earlyStop && len(result.Games) < bestOf {
		return Score{}, ErrInvalidResult
	}
	winner := winnerOf(ruleset.Decision, won, total)
	if winner < 0 && !drawAllowed {
		return Score{}, ErrDrawNotAllowed
	}
	score := won
	if ruleset.Decision == ByAggregate {
		score = [2]int{sign * total[0], sign * total[1]}
	}
	return Score{Outcome: Played, Score: score, Winner: winner, gameDiff: [2]int{won[0] - won[1], won[1] - won[0]}, totals: total}, nil
}

func forfeitScore(slots []int, need int) (Score, error) {
	switch {
	case slices.Equal(slots, []int{1, 2}), slices.Equal(slots, []int{2, 1}):
		return Score{Outcome: DoubleForfeit, Winner: -1}, nil
	case slices.Equal(slots, []int{2}):
		return Score{Outcome: Forfeit, Score: [2]int{need, 0}, Winner: 0, gameDiff: [2]int{need, -need}}, nil
	case slices.Equal(slots, []int{1}):
		return Score{Outcome: Forfeit, Score: [2]int{0, need}, Winner: 1, gameDiff: [2]int{-need, need}}, nil
	}
	return Score{}, ErrInvalidResult
}

func winnerOf(decision Decision, won, total [2]int) int {
	order := 0
	if decision != ByAggregate {
		order = cmp.Compare(won[0], won[1])
	}
	if order == 0 && decision != ByGames {
		order = cmp.Compare(total[0], total[1])
	}
	switch {
	case order > 0:
		return 0
	case order < 0:
		return 1
	}
	return -1
}
