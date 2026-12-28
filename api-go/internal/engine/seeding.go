package engine

import (
	"cmp"
	"slices"
)

// BracketOrder donne l'ordre des seeds au premier tour d'un arbre de size places.
func BracketOrder(size int) []int {
	order := []int{1}
	for len(order) < size {
		total := 2*len(order) + 1
		next := make([]int, 0, 2*len(order))
		for _, seed := range order {
			next = append(next, seed, total-seed)
		}
		order = next
	}
	return order
}

// bracketSize : plus petite puissance de 2 supérieure ou égale à count, et au moins minimum.
func bracketSize(count, minimum int) int {
	size := minimum
	for size < count {
		size *= 2
	}
	return size
}

// Serpentine répartit les éléments par rangées, de gauche à droite puis de droite à gauche.
func Serpentine[T any](items []T, groups int) [][]T {
	result := make([][]T, groups)
	for i, item := range items {
		column := i % groups
		if i/groups%2 == 1 {
			column = groups - 1 - column
		}
		result[column] = append(result[column], item)
	}
	return result
}

// Qualified est un qualifié avec son groupe et son rang d'origine.
type Qualified struct {
	Group int
	Rank  int
	Entry string
}

// SeparateGroups évite au premier tour les rencontres entre membres d'un même groupe (formats/README.md, § 6).
func SeparateGroups(chosen []Qualified) []Qualified {
	seeds := slices.Clone(chosen)
	size := bracketSize(len(seeds), 1)
	if size < 2 {
		return seeds
	}
	order := BracketOrder(size)
	opponent := make([]int, size+1)
	for i, seed := range order {
		opponent[seed] = order[i^1]
	}
	conflict := func(seed int) bool {
		other := opponent[seed]
		return seed <= len(seeds) && other <= len(seeds) && seeds[seed-1].Group == seeds[other-1].Group
	}
	for top := 1; top <= size/2; top++ {
		if !conflict(top) {
			continue
		}
		low := opponent[top]
		var others []int
		for seed := 1; seed <= len(seeds); seed++ {
			if seed != low && seeds[seed-1].Rank == seeds[low-1].Rank {
				others = append(others, seed)
			}
		}
		slices.SortFunc(others, func(a, b int) int {
			return cmp.Or(cmp.Compare(max(a-low, low-a), max(b-low, low-b)), cmp.Compare(b, a))
		})
		for _, other := range others {
			seeds[low-1], seeds[other-1] = seeds[other-1], seeds[low-1]
			if !conflict(low) && !conflict(other) {
				break
			}
			seeds[low-1], seeds[other-1] = seeds[other-1], seeds[low-1]
		}
	}
	return seeds
}
