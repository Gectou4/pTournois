use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use crate::board::Board;
use crate::config::{BestOfOverride, SingleEliminationConfig};
use crate::encounter::{Encounter, GroupKind, Key, Occupant, Outcome, Source, State};
use crate::error::{EngineError, Result, ensure};
use crate::qualification::Qualification;
use crate::rules::{Decision, MatchRules};
use crate::seeding::{Seed, bracket_order};
use crate::stage::{Format, SnapshotError, occupant};
use crate::standing::{GroupStanding, Row, Stats};

/// Ce qui distingue un arbre d'un autre.
pub(crate) trait Tree: Debug + Send + Sync {
    /// Effectif minimal, effectif maximal, taille minimale de l'arbre.
    const LIMITS: (usize, usize, usize);

    fn series(&self) -> &Series;

    /// Participants encore en lice quand l'arbre s'arrête.
    fn stop_at(&self) -> usize {
        1
    }

    /// Rencontres créées après le tableau principal.
    fn build_rest(&self, board: &mut Board, rounds: u32) -> Result<()>;

    fn after_refresh(&self, _board: &mut Board) {}

    fn is_final(&self, key: Key, rounds: u32) -> bool;

    /// Palier de sortie du perdant ; plus grand : éliminé plus tard. `None` : pas éliminé.
    fn exit_level(&self, board: &Board, encounter: &Encounter, rounds: u32) -> Option<u32>;
}

/// Nombre de manches de chaque rencontre d'un arbre.
#[derive(Debug)]
pub(crate) struct Series {
    best_of: u32,
    overrides: Vec<BestOfOverride>,
    decision: Decision,
}

impl Series {
    pub fn new(best_of: Option<u32>, overrides: &[BestOfOverride], rules: MatchRules) -> Self {
        Self { best_of: best_of.unwrap_or(rules.best_of), overrides: overrides.to_vec(), decision: rules.decision }
    }

    /// Ajoute un duel ; `last_round` est le dernier tour de sa partie d'arbre.
    pub fn add(&self, board: &mut Board, key: Key, last_round: u32, sources: [Source; 2]) -> Result<()> {
        let from_end = last_round - key.round + 1;
        let best_of = self
            .overrides
            .iter()
            .find(|item| item.bracket.kind() == key.kind && item.rounds_from_end.is_none_or(|wanted| wanted == from_end))
            .map_or(self.best_of, |item| item.best_of);
        ensure(best_of % 2 == 1 || self.decision != Decision::Games, EngineError::InvalidConfig)?;
        board.add(Encounter::new(key, best_of, sources))
    }
}

/// Arbre à élimination. Chaque place suit sa source explicite (ADR 0002).
#[derive(Debug)]
pub(crate) struct Elimination<T>(pub T);

impl<T: Tree> Elimination<T> {
    /// Nombre de tours de l'arbre complet, même s'il est arrêté avant la finale.
    fn rounds(&self, board: &Board) -> u32 {
        let last = board.encounters().iter().filter(|e| e.key.kind == GroupKind::Winners).map(|e| e.key.round).max();
        last.unwrap_or(0) + self.0.stop_at().ilog2()
    }

    /// Participants par palier, du meilleur au moins bon.
    fn tiers(&self, board: &Board) -> Vec<Vec<Seed>> {
        let rounds = self.rounds(board);
        // Le second nombre sépare le vainqueur et le perdant de la petite finale.
        let mut out: BTreeMap<Seed, (u32, u32)> = BTreeMap::new();
        for encounter in board.encounters() {
            let State::Completed(outcome) = encounter.state else {
                continue;
            };
            let double = outcome == Outcome::DoubleForfeit;
            let losers: Vec<Seed> =
                if double { encounter.present().collect() } else { encounter.loser.entry().into_iter().collect() };
            let level = if encounter.key.kind == GroupKind::ThirdPlace {
                if !double && let Some(winner) = encounter.winner.entry() {
                    out.insert(winner, (rounds - 1, 2));
                }
                Some((rounds - 1, u32::from(!double)))
            } else {
                self.0.exit_level(board, encounter, rounds).map(|level| (level, 0))
            };
            if let Some(level) = level {
                out.extend(losers.into_iter().map(|seed| (seed, level)));
            }
        }
        let mut tiers: BTreeMap<(u32, u32), Vec<Seed>> = BTreeMap::new();
        for seed in Seed::all(board.count) {
            tiers.entry(out.get(&seed).copied().unwrap_or((u32::MAX, 0))).or_default().push(seed);
        }
        tiers.into_values().rev().collect()
    }
}

impl<T: Tree> Format for Elimination<T> {
    fn draw_allowed(&self) -> bool {
        false
    }

    fn build(&self, board: &mut Board) -> Result<()> {
        ensure(board.encounters().is_empty(), EngineError::StageComplete)?;
        let (minimum, maximum, minimum_size) = T::LIMITS;
        ensure(board.count >= minimum, EngineError::NotEnoughEntries)?;
        ensure(board.count <= maximum, EngineError::InvalidConfig)?;
        let size = board.count.next_power_of_two().max(minimum_size);
        ensure(self.0.stop_at() < size, EngineError::InvalidConfig)?;
        let rounds = size.ilog2();
        let mut first = bracket_order(size).into_iter().map(|seed| Source::Seed(Seed::from_index(seed - 1).number()));
        for round in 1..=rounds - self.0.stop_at().ilog2() {
            for position in 1..=(size >> round) as u32 {
                let feeder = |position| Source::Winner(Key::new(GroupKind::Winners, round - 1, position));
                let sources = match (round, first.next(), first.next()) {
                    (1, Some(a), Some(b)) => [a, b],
                    _ => [feeder(2 * position - 1), feeder(2 * position)],
                };
                self.0.series().add(board, Key::new(GroupKind::Winners, round, position), rounds, sources)?;
            }
        }
        self.0.build_rest(board, rounds)
    }

    fn refresh(&self, board: &mut Board) -> Result<()> {
        // Chaque rencontre vient après ses sources : un seul passage suffit.
        board.settle_all(false, |board, i| {
            Some(board.encounters()[i].slots.iter().map(|slot| occupant(board, slot.source)).collect())
        })?;
        self.0.after_refresh(board);
        Ok(())
    }

    fn check_correction(&self, board: &Board, encounter: &Encounter) -> Result<()> {
        let started = self.dependents(board, encounter.key).iter().any(|key| board.journal.results.contains_key(key));
        ensure(!started, EngineError::DownstreamStarted)
    }

    fn dependents(&self, board: &Board, key: Key) -> Vec<Key> {
        let mut reached = BTreeSet::from([key]);
        let mut dependents = Vec::new();
        for other in board.encounters() {
            if other.slots.iter().filter_map(|slot| slot.source.feeder()).any(|feeder| reached.contains(&feeder)) {
                reached.insert(other.key);
                dependents.push(other.key);
            }
        }
        dependents
    }

    fn standings(&self, board: &Board) -> Vec<GroupStanding> {
        let rounds = self.rounds(board);
        let final_without_winner = board.is_over()
            && board
                .encounters()
                .iter()
                .any(|e| e.state == State::Completed(Outcome::DoubleForfeit) && self.0.is_final(e.key, rounds));
        let mut rows = Vec::new();
        for (i, tier) in self.tiers(board).into_iter().enumerate() {
            let start = Seed::from_index(rows.len()).number();
            let end = start + Seed::from_index(tier.len()).number() - 2;
            let placement = if i == 0 && final_without_winner { (2, 2) } else { (start, end) };
            rows.extend((start..).zip(tier).map(|(rank, seed)| Row {
                rank,
                seed,
                status: None,
                placement: Some(placement),
                stats: Stats::default(),
            }));
        }
        vec![GroupStanding { group: 1, rows }]
    }

    /// Un nombre qui coupe un palier est refusé, et un participant retiré n'est pas remplacé.
    fn qualifiers(&self, board: &Board, rule: &Qualification) -> Result<Vec<Seed>> {
        let wanted = rule.per_group as usize;
        let mut chosen = Vec::new();
        for tier in self.tiers(board) {
            chosen.extend(tier);
            if chosen.len() >= wanted {
                break;
            }
        }
        ensure(chosen.len() == wanted, EngineError::InvalidConfig)?;
        chosen.retain(|&seed| !board.journal.is_withdrawn(seed));
        Ok(chosen)
    }

    /// Place chaque rencontre après celles qui l'alimentent, sans changer l'ordre reçu quand il convient.
    fn sort(&self, encounters: Vec<Encounter>) -> std::result::Result<Vec<Encounter>, SnapshotError> {
        let mut waiting: Vec<Encounter> = encounters;
        let mut known = BTreeSet::new();
        let mut sorted = Vec::with_capacity(waiting.len());
        while let Some(first) = waiting.first().map(|encounter| encounter.key) {
            let before = waiting.len();
            let mut blocked = Vec::new();
            for encounter in waiting {
                if encounter.slots.iter().filter_map(|slot| slot.source.feeder()).all(|feeder| known.contains(&feeder)) {
                    known.insert(encounter.key);
                    sorted.push(encounter);
                } else {
                    blocked.push(encounter);
                }
            }
            if blocked.len() == before {
                return Err(SnapshotError::Source(first));
            }
            waiting = blocked;
        }
        Ok(sorted)
    }
}

/// Élimination simple (`formats/single-elimination.md`).
#[derive(Debug)]
pub(crate) struct SingleElimination {
    series: Series,
    third_place: bool,
    stop_at: usize,
}

impl SingleElimination {
    pub fn new(config: &SingleEliminationConfig, rules: MatchRules) -> Self {
        Self {
            series: Series::new(config.best_of, &config.best_of_overrides, rules),
            third_place: config.third_place_match,
            stop_at: config.stop_at as usize,
        }
    }
}

impl Tree for SingleElimination {
    const LIMITS: (usize, usize, usize) = (2, 256, 2);

    fn series(&self) -> &Series {
        &self.series
    }

    fn stop_at(&self) -> usize {
        self.stop_at
    }

    fn build_rest(&self, board: &mut Board, rounds: u32) -> Result<()> {
        if !self.third_place {
            return Ok(());
        }
        ensure(board.count >= 4, EngineError::InvalidConfig)?;
        let loser = |position| Source::Loser(Key::new(GroupKind::Winners, rounds - 1, position));
        self.series.add(board, Key::new(GroupKind::ThirdPlace, 1, 1), 1, [loser(1), loser(2)])
    }

    fn is_final(&self, key: Key, rounds: u32) -> bool {
        key.kind == GroupKind::Winners && key.round == rounds
    }

    fn exit_level(&self, _board: &Board, encounter: &Encounter, rounds: u32) -> Option<u32> {
        let plays_for_third =
            self.third_place && encounter.key.round + 1 == rounds && encounter.state != State::Completed(Outcome::DoubleForfeit);
        (!plays_for_third).then_some(encounter.key.round)
    }
}

/// La rencontre est gagnée par sa première place.
pub(crate) fn first_side_won(encounter: &Encounter) -> bool {
    encounter.winner != Occupant::Unknown && encounter.slots.first().is_some_and(|slot| slot.occupant == encounter.winner)
}
