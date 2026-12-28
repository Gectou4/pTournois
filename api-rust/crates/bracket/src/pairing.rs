//! Appariement suisse : le moins de revanches possible, puis le premier dans l'ordre des candidats (ADR 0005).
//!
//! Sur `n` participants encore libres, le nombre minimal de revanches vaut `n / 2` moins la taille d'un
//! couplage maximal du graphe sans revanche. Ce test est exact : aucun choix n'est jamais remis en cause.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::seeding::Seed;

/// Apparie des participants rangés en paquets pairs ; dans chaque paire, le mieux classé d'abord.
pub(crate) fn pairs(order: &[Seed], packets: &[Vec<Seed>], met: impl Fn(Seed, Seed) -> bool) -> Vec<[Seed; 2]> {
    let flat = packets.concat();
    let met = flat.iter().map(|&a| flat.iter().map(|&b| a != b && met(a, b)).collect()).collect();
    let rank = |seed: Seed| order.iter().position(|&other| other == seed);
    Graph::new(met)
        .solve(packets.iter().map(Vec::len))
        .into_iter()
        .map(|[i, j]| if rank(flat[i]) < rank(flat[j]) { [flat[i], flat[j]] } else { [flat[j], flat[i]] })
        .collect()
}

struct Graph {
    met: Vec<Vec<bool>>,
    free: Vec<bool>,
    /// Partenaire dans le couplage courant, formé seulement de paires inédites.
    mate: Vec<Option<usize>>,
}

impl Graph {
    fn new(met: Vec<Vec<bool>>) -> Self {
        Self { free: vec![true; met.len()], mate: vec![None; met.len()], met }
    }

    fn solve(mut self, sizes: impl Iterator<Item = usize>) -> Vec<[usize; 2]> {
        self.complete();
        let mut budget = self.rematches_needed();
        let mut pairs = Vec::new();
        let mut start = 0;
        for size in sizes {
            let packet = start..start + size;
            start = packet.end;
            for first in packet.clone() {
                if !self.free[first] {
                    continue;
                }
                for other in self.candidates(first, &packet) {
                    let cost = usize::from(self.met[first][other]);
                    if cost <= budget && self.accept(first, other, budget - cost) {
                        budget -= cost;
                        pairs.push([first, other]);
                        break;
                    }
                }
            }
        }
        pairs
    }

    /// Son paquet du dernier au premier, puis les suivants ; les revanches après tous les autres.
    fn candidates(&self, first: usize, packet: &Range<usize>) -> Vec<usize> {
        let line = packet.clone().rev().chain(packet.end..self.met.len()).filter(|&other| other != first && self.free[other]);
        let (rematches, mut candidates): (Vec<usize>, Vec<usize>) = line.partition(|&other| self.met[first][other]);
        candidates.extend(rematches);
        candidates
    }

    /// Retire la paire si les participants restants se complètent en `budget` revanches au plus.
    fn accept(&mut self, first: usize, other: usize, budget: usize) -> bool {
        let saved = (self.free.clone(), self.mate.clone());
        for vertex in [first, other] {
            if let Some(partner) = self.mate[vertex].take() {
                self.mate[partner] = None;
            }
            self.free[vertex] = false;
        }
        if self.rematches_needed() > budget {
            self.complete();
        }
        let accepted = self.rematches_needed() <= budget;
        if !accepted {
            (self.free, self.mate) = saved;
        }
        accepted
    }

    fn alone(&self) -> Vec<usize> {
        (0..self.free.len()).filter(|&vertex| self.free[vertex] && self.mate[vertex].is_none()).collect()
    }

    fn rematches_needed(&self) -> usize {
        self.alone().len() / 2
    }

    /// Rend le couplage maximal (algorithme d'Edmonds).
    fn complete(&mut self) {
        for vertex in self.alone() {
            if self.mate[vertex].is_none() {
                self.augment(vertex);
            }
        }
    }

    /// Cherche une chaîne augmentante depuis `root`, en contractant les cycles impairs.
    fn augment(&mut self, root: usize) {
        let count = self.met.len();
        let mut parent: Vec<Option<usize>> = vec![None; count];
        let mut base: Vec<usize> = (0..count).collect();
        let mut used = vec![false; count];
        used[root] = true;
        let mut queue = vec![root];
        let mut head = 0;
        while let Some(&v) = queue.get(head) {
            head += 1;
            for to in 0..count {
                if !self.free[to] || to == v || self.met[v][to] || base[v] == base[to] || self.mate[v] == Some(to) {
                    continue;
                }
                if to == root || self.mate[to].is_some_and(|mate| parent[mate].is_some()) {
                    let common = self.common_base(v, to, &base, &parent);
                    let mut blossom = BTreeSet::new();
                    self.mark(v, to, common, &base, &mut parent, &mut blossom);
                    self.mark(to, v, common, &base, &mut parent, &mut blossom);
                    for i in 0..count {
                        if blossom.contains(&base[i]) {
                            base[i] = common;
                            if !used[i] {
                                used[i] = true;
                                queue.push(i);
                            }
                        }
                    }
                } else if parent[to].is_none() {
                    parent[to] = Some(v);
                    let Some(mate) = self.mate[to] else {
                        self.flip(to, &parent);
                        return;
                    };
                    used[mate] = true;
                    queue.push(mate);
                }
            }
        }
    }

    /// Remonte un côté du cycle jusqu'à sa base commune.
    fn mark(
        &self,
        mut vertex: usize,
        mut child: usize,
        common: usize,
        base: &[usize],
        parent: &mut [Option<usize>],
        blossom: &mut BTreeSet<usize>,
    ) {
        while base[vertex] != common {
            let Some(mate) = self.mate[vertex] else { return };
            blossom.extend([base[vertex], base[mate]]);
            parent[vertex] = Some(child);
            child = mate;
            let Some(next) = parent[mate] else { return };
            vertex = next;
        }
    }

    fn common_base(&self, a: usize, b: usize, base: &[usize], parent: &[Option<usize>]) -> usize {
        let up = |vertex: usize| self.mate[base[vertex]].and_then(|mate| parent[mate]);
        let mut seen = BTreeSet::new();
        let mut vertex = Some(a);
        while let Some(current) = vertex {
            seen.insert(base[current]);
            vertex = up(current);
        }
        let mut current = b;
        while !seen.contains(&base[current]) {
            let Some(next) = up(current) else { break };
            current = next;
        }
        base[current]
    }

    /// Inverse la chaîne trouvée : une paire de plus.
    fn flip(&mut self, end: usize, parent: &[Option<usize>]) {
        let mut vertex = Some(end);
        while let Some(to) = vertex {
            let Some(previous) = parent[to] else { return };
            vertex = self.mate[previous];
            self.mate[to] = Some(previous);
            self.mate[previous] = Some(to);
        }
    }
}
