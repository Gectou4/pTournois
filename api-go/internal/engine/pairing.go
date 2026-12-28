package engine

import "slices"

const alone = -1

// pairing apparie un tour de suisse sans retour arrière : le nombre minimal de revanches vaut
// la moitié des participants que laisse seuls un couplage maximal des paires inédites. Une paire
// est donc définitive dès que les participants restants se complètent dans ce budget.
type pairing struct {
	met   [][]bool
	fresh [][]int // adversaires inédits
	free  []bool
	mate  []int // partenaire dans le couplage courant
}

// swissPairs apparie des paquets pairs ; order va du mieux au moins bien classé.
func swissPairs(order []string, packets [][]string, met func(a, b string) bool) [][2]string {
	flat := slices.Concat(packets...)
	p := &pairing{}
	for i, a := range flat {
		line := make([]bool, len(flat))
		var fresh []int
		for j, b := range flat {
			line[j] = met(a, b)
			if i != j && !line[j] {
				fresh = append(fresh, j)
			}
		}
		p.met, p.fresh = append(p.met, line), append(p.fresh, fresh)
		p.free, p.mate = append(p.free, true), append(p.mate, alone)
	}
	rank := make(map[string]int, len(order))
	for i, entry := range order {
		rank[entry] = i
	}
	var pairs [][2]string
	for _, pair := range p.solve(packets) {
		a, b := flat[pair[0]], flat[pair[1]]
		if rank[a] > rank[b] {
			a, b = b, a
		}
		pairs = append(pairs, [2]string{a, b})
	}
	return pairs
}

func (p *pairing) solve(packets [][]string) [][2]int {
	p.complete()
	budget := p.rematches()
	var pairs [][2]int
	start := 0
	for _, packet := range packets {
		end := start + len(packet)
		for first := start; first < end; first++ {
			if !p.free[first] {
				continue
			}
			for _, other := range p.candidates(first, start, end) {
				cost := 0
				if p.met[first][other] {
					cost = 1
				}
				if cost <= budget && p.accept(first, other, budget-cost) {
					budget -= cost
					pairs = append(pairs, [2]int{first, other})
					break
				}
			}
		}
		start = end
	}
	return pairs
}

// candidates : son paquet du dernier au premier, puis les suivants ; les revanches après tous les autres.
func (p *pairing) candidates(first, start, end int) []int {
	var fresh, rematches []int
	consider := func(other int) {
		switch {
		case other == first || !p.free[other]:
		case p.met[first][other]:
			rematches = append(rematches, other)
		default:
			fresh = append(fresh, other)
		}
	}
	for other := end - 1; other >= start; other-- {
		consider(other)
	}
	for other := end; other < len(p.met); other++ {
		consider(other)
	}
	return append(fresh, rematches...)
}

// accept retire la paire si les autres se complètent en budget revanches au plus.
func (p *pairing) accept(first, other, budget int) bool {
	free, mate := slices.Clone(p.free), slices.Clone(p.mate)
	for _, vertex := range []int{first, other} {
		if partner := p.mate[vertex]; partner != alone {
			p.mate[partner], p.mate[vertex] = alone, alone
		}
		p.free[vertex] = false
	}
	if p.rematches() > budget {
		p.complete()
	}
	if p.rematches() <= budget {
		return true
	}
	p.free, p.mate = free, mate
	return false
}

func (p *pairing) rematches() int {
	count := 0
	for vertex, free := range p.free {
		if free && p.mate[vertex] == alone {
			count++
		}
	}
	return count / 2
}

// complete rend le couplage maximal (algorithme d'Edmonds).
func (p *pairing) complete() {
	for vertex, free := range p.free {
		if free && p.mate[vertex] == alone {
			p.augment(vertex)
		}
	}
}

// augment cherche une chaîne augmentante depuis root, en contractant les cycles impairs.
func (p *pairing) augment(root int) {
	count := len(p.met)
	parent, base, used := make([]int, count), make([]int, count), make([]bool, count)
	for i := range count {
		parent[i], base[i] = alone, i
	}
	used[root] = true
	queue := []int{root}
	for head := 0; head < len(queue); head++ {
		v := queue[head]
		for _, to := range p.fresh[v] {
			if !p.free[to] || base[v] == base[to] || p.mate[v] == to {
				continue
			}
			if to == root || p.mate[to] != alone && parent[p.mate[to]] != alone {
				common := p.commonBase(v, to, base, parent)
				blossom := make([]bool, count)
				p.contract(v, to, common, base, parent, blossom)
				p.contract(to, v, common, base, parent, blossom)
				for i := range count {
					if blossom[base[i]] {
						base[i] = common
						if !used[i] {
							used[i] = true
							queue = append(queue, i)
						}
					}
				}
				continue
			}
			if parent[to] != alone {
				continue
			}
			parent[to] = v
			if p.mate[to] == alone {
				for to != alone {
					previous := parent[to]
					next := p.mate[previous]
					p.mate[to], p.mate[previous] = previous, to
					to = next
				}
				return
			}
			used[p.mate[to]] = true
			queue = append(queue, p.mate[to])
		}
	}
}

func (p *pairing) contract(vertex, child, common int, base, parent []int, blossom []bool) {
	for base[vertex] != common {
		mate := p.mate[vertex]
		blossom[base[vertex]], blossom[base[mate]] = true, true
		parent[vertex] = child
		child, vertex = mate, parent[mate]
	}
}

func (p *pairing) commonBase(a, b int, base, parent []int) int {
	seen := make([]bool, len(base))
	for {
		a = base[a]
		seen[a] = true
		if p.mate[a] == alone {
			break
		}
		a = parent[p.mate[a]]
	}
	for !seen[base[b]] {
		b = parent[p.mate[base[b]]]
	}
	return base[b]
}
