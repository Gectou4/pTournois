use std::cmp::Reverse;

use crate::board::Board;
use crate::config::{FirstRound, SwissConfig};
use crate::encounter::{Encounter, GroupKind, Key, Occupant, Outcome, Source, State};
use crate::error::{EngineError, Result, ensure};
use crate::league::{League, Tally};
use crate::pairing;
use crate::qualification::Qualification;
use crate::round_robin::candidates;
use crate::rules::MatchRules;
use crate::seeding::Seed;
use crate::stage::Format;
use crate::standing::{EntryStatus, GroupStanding, Row, Stats};

const MINIMUM: usize = 4;
const MAXIMUM: usize = 256;

#[derive(Clone, Copy, Debug)]
struct Thresholds {
    wins: i64,
    losses: i64,
}

/// Système suisse (`formats/swiss.md`).
#[derive(Debug)]
pub(crate) struct Swiss {
    league: League,
    thresholds: Option<Thresholds>,
    rounds: u32,
    fold: bool,
    best_of: u32,
    best_of_decisive: u32,
}

impl Swiss {
    pub fn new(config: &SwissConfig, count: usize, rules: MatchRules) -> Result<Self> {
        ensure(count >= MINIMUM, EngineError::NotEnoughEntries)?;
        ensure(count <= MAXIMUM, EngineError::InvalidConfig)?;
        let thresholds = match (config.wins_to_advance, config.losses_to_eliminate) {
            (Some(wins), Some(losses)) => Some(Thresholds { wins: wins.into(), losses: losses.into() }),
            _ => None,
        };
        let rounds = config.rounds.unwrap_or_else(|| Self::default_rounds(count));
        ensure(thresholds.is_some() || rounds as usize <= count.div_ceil(2), EngineError::InvalidConfig)?;
        let best_of = config.best_of.unwrap_or(rules.best_of);
        Ok(Self {
            league: League { points: config.points, tie_breakers: config.tie_breakers.clone() },
            thresholds,
            rounds,
            fold: config.first_round == FirstRound::Fold,
            best_of,
            best_of_decisive: config.best_of_decisive.unwrap_or(best_of),
        })
    }

    /// Nombre de tours nécessaires pour départager cet effectif.
    pub fn default_rounds(count: usize) -> u32 {
        count.next_power_of_two().ilog2()
    }

    fn completed(board: &Board) -> Vec<&Encounter> {
        board.encounters().iter().filter(|encounter| encounter.state.is_completed()).collect()
    }

    /// Paires qui se sont rencontrées, une fois par rencontre.
    fn duels(board: &Board) -> impl Iterator<Item = [Seed; 2]> + '_ {
        board.encounters().iter().filter(|encounter| encounter.state.is_completed()).filter_map(|encounter| {
            match encounter.sides() {
                [Occupant::Entry(a), Occupant::Entry(b)] => Some([a, b]),
                _ => None,
            }
        })
    }

    fn tallies(&self, board: &Board) -> Vec<Tally> {
        let mut tallies = self.league.tally(board.count, &Self::completed(board));
        for [a, b] in Self::duels(board) {
            tallies[a.index()].buchholz += tallies[b.index()].points;
            tallies[b.index()].buchholz += tallies[a.index()].points;
        }
        tallies
    }

    fn status(&self, board: &Board, seed: Seed, tally: &Tally) -> EntryStatus {
        if board.journal.is_withdrawn(seed) {
            return EntryStatus::Withdrawn;
        }
        match self.thresholds {
            Some(limits) if tally.wins >= limits.wins => EntryStatus::Advanced,
            Some(limits) if tally.losses >= limits.losses => EntryStatus::Eliminated,
            _ => EntryStatus::Active,
        }
    }

    fn running(&self, board: &Board, tallies: &[Tally]) -> Vec<Seed> {
        Seed::all(board.count).filter(|&seed| self.status(board, seed, &tallies[seed.index()]) == EntryStatus::Active).collect()
    }

    fn first_round(&self, order: &[Seed]) -> Vec<[Seed; 2]> {
        let (top, bottom) = order.split_at(order.len() / 2);
        if self.fold {
            top.iter().copied().zip(bottom.iter().rev().copied()).map(<[Seed; 2]>::from).collect()
        } else {
            top.iter().copied().zip(bottom.iter().copied()).map(<[Seed; 2]>::from).collect()
        }
    }

    fn next_round(board: &Board, order: &[Seed], tallies: &[Tally]) -> Vec<[Seed; 2]> {
        let mut met = vec![vec![false; board.count]; board.count];
        for [a, b] in Self::duels(board) {
            met[a.index()][b.index()] = true;
            met[b.index()][a.index()] = true;
        }
        pairing::pairs(order, &packets(order, tallies), |a, b| met[a.index()][b.index()])
    }

    /// Un des deux peut se qualifier ou être éliminé dans cette rencontre.
    fn is_decisive(&self, sources: [Source; 2], tallies: &[Tally]) -> bool {
        self.thresholds.is_some_and(|limits| {
            sources.into_iter().any(|source| {
                matches!(source, Source::Entry(seed)
                    if tallies[seed.index()].wins == limits.wins - 1 || tallies[seed.index()].losses == limits.losses - 1)
            })
        })
    }
}

/// Dernier parmi ceux qui ont reçu le moins de byes ; sans objet pour un effectif pair.
fn exempted(board: &Board, order: &[Seed]) -> Option<Seed> {
    let mut byes = vec![0_u32; board.count];
    for encounter in board.encounters() {
        if let (State::Completed(Outcome::Bye), Occupant::Entry(seed)) = (encounter.state, encounter.winner) {
            byes[seed.index()] += 1;
        }
    }
    if order.len() % 2 == 1 { order.iter().rev().copied().min_by_key(|seed| byes[seed.index()]) } else { None }
}

/// Groupe par bilan ; le dernier d'un paquet impair passe en tête du suivant.
fn packets(order: &[Seed], tallies: &[Tally]) -> Vec<Vec<Seed>> {
    let record = |seed: &Seed| (tallies[seed.index()].points, tallies[seed.index()].losses);
    let mut packets = Vec::new();
    let mut carried = None;
    for same in order.chunk_by(|a, b| record(a) == record(b)) {
        let mut packet: Vec<Seed> = carried.take().into_iter().chain(same.iter().copied()).collect();
        if packet.len() % 2 == 1 {
            carried = packet.pop();
        }
        if !packet.is_empty() {
            packets.push(packet);
        }
    }
    packets
}

impl Format for Swiss {
    fn draw_allowed(&self) -> bool {
        self.thresholds.is_none()
    }

    fn build(&self, board: &mut Board) -> Result<()> {
        ensure(board.round_done(), EngineError::RoundNotComplete)?;
        ensure(!self.is_complete(board), EngineError::StageComplete)?;
        let tallies = self.tallies(board);
        let mut order = self.running(board, &tallies);
        order.sort_by_key(|seed| {
            let tally = &tallies[seed.index()];
            (Reverse(tally.points), tally.losses, Reverse(tally.buchholz), *seed)
        });
        let bye = exempted(board, &order);
        order.retain(|&seed| Some(seed) != bye);
        let round = board.round() + 1;
        let pairs = if round == 1 { self.first_round(&order) } else { Self::next_round(board, &order, &tallies) };
        let duels = pairs.into_iter().map(|pair| pair.map(Source::Entry));
        for (position, sources) in (1..).zip(duels.chain(bye.map(|seed| [Source::Entry(seed), Source::Empty]))) {
            let best_of = if self.is_decisive(sources, &tallies) { self.best_of_decisive } else { self.best_of };
            ensure(best_of % 2 == 1 || self.draw_allowed(), EngineError::InvalidConfig)?;
            board.add(Encounter::new(Key::new(GroupKind::Swiss, round, position), best_of, sources))?;
        }
        Ok(())
    }

    fn refresh(&self, board: &mut Board) -> Result<()> {
        board.settle_all(self.draw_allowed(), |_, _| None)
    }

    /// Un résultat n'est plus corrigeable quand il a servi à apparier le tour suivant.
    fn check_correction(&self, board: &Board, encounter: &Encounter) -> Result<()> {
        ensure(encounter.key.round == board.round(), EngineError::DownstreamStarted)
    }

    fn is_complete(&self, board: &Board) -> bool {
        board.round() > 0
            && board.round_done()
            && ((self.thresholds.is_none() && board.round() >= self.rounds)
                || self.running(board, &self.tallies(board)).is_empty())
    }

    fn standings(&self, board: &Board) -> Vec<GroupStanding> {
        let tallies = self.tallies(board);
        let encounters = Self::completed(board);
        let status = |seed: Seed| self.status(board, seed, &tallies[seed.index()]);
        let (advanced, others) = Seed::all(board.count).partition(|&seed| status(seed) == EntryStatus::Advanced);
        let ranked = [advanced, others].into_iter().flat_map(|entries| self.league.order(entries, &encounters, &tallies));
        let rows = (1..)
            .zip(ranked)
            .map(|(rank, seed)| {
                let tally = &tallies[seed.index()];
                let stats = Stats { buchholz: Some(tally.buchholz), ..tally.stats() };
                Row { rank, seed, status: Some(status(seed)), placement: None, stats }
            })
            .collect();
        vec![GroupStanding { group: 1, rows }]
    }

    fn accepts(&self, rule: &Qualification) -> bool {
        !rule.all_advanced || self.thresholds.is_some()
    }

    fn qualifiers(&self, board: &Board, rule: &Qualification) -> Result<Vec<Seed>> {
        let standings = self.standings(board);
        if !rule.all_advanced {
            return rule.select(&candidates(board, standings));
        }
        let rows = standings.into_iter().flat_map(|standing| standing.rows);
        Ok(rows.filter(|row| row.status == Some(EntryStatus::Advanced)).map(|row| row.seed).collect())
    }
}
