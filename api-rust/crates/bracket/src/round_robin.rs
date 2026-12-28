use crate::board::Board;
use crate::config::{OnWithdrawal, RoundRobinConfig};
use crate::encounter::{Encounter, Key, Source, State};
use crate::error::{EngineError, Result, ensure};
use crate::league::League;
use crate::qualification::{Candidate, Qualification};
use crate::rules::MatchRules;
use crate::seeding::{Seed, serpentine};
use crate::stage::Format;
use crate::standing::{GroupStanding, Row};

const MAX_POOL_SIZE: usize = 32;

/// Poules (`formats/round-robin.md`).
#[derive(Debug)]
pub(crate) struct RoundRobin {
    league: League,
    groups: usize,
    two_legs: bool,
    best_of: u32,
    void_all: bool,
}

impl RoundRobin {
    pub fn new(config: &RoundRobinConfig, rules: MatchRules) -> Self {
        Self {
            league: League { points: config.points, tie_breakers: config.tie_breakers.clone() },
            groups: config.groups as usize,
            two_legs: config.legs == 2,
            best_of: config.best_of.unwrap_or(rules.best_of),
            void_all: config.on_withdrawal == OnWithdrawal::VoidAll,
        }
    }

    /// Rencontre effacée par le retrait d'un de ses participants.
    fn is_void(&self, board: &Board, encounter: &Encounter) -> bool {
        self.void_all && encounter.present().any(|seed| board.journal.is_withdrawn(seed))
    }
}

/// Méthode du cercle : le premier reste fixe, les autres tournent d'un cran par journée.
fn days(pool: &[Seed]) -> Vec<Vec<[Seed; 2]>> {
    let mut circle: Vec<Option<Seed>> = pool.iter().copied().map(Some).collect();
    if circle.len() % 2 == 1 {
        circle.push(None);
    }
    let size = circle.len();
    (0..size.saturating_sub(1))
        .map(|day| {
            let pairs = (0..size / 2)
                .filter_map(|i| {
                    let (a, b) = (circle[i]?, circle[size - 1 - i]?);
                    Some(if i == 0 && day % 2 == 1 { [b, a] } else { [a, b] })
                })
                .collect();
            circle[1..].rotate_right(1);
            pairs
        })
        .collect()
}

impl Format for RoundRobin {
    fn build(&self, board: &mut Board) -> Result<()> {
        ensure(board.encounters().is_empty(), EngineError::StageComplete)?;
        ensure(board.count >= 2 * self.groups, EngineError::NotEnoughEntries)?;
        board.pools = serpentine(Seed::all(board.count), self.groups);
        ensure(board.pools.iter().all(|pool| pool.len() <= MAX_POOL_SIZE), EngineError::InvalidConfig)?;
        for (group, pool) in (1..).zip(board.pools.clone()) {
            let mut days = days(&pool);
            if self.two_legs {
                days.extend(days.clone().into_iter().map(|day| day.into_iter().map(|[a, b]| [b, a]).collect()));
            }
            for (round, pairs) in (1..).zip(days) {
                for (position, pair) in (1..).zip(pairs) {
                    board.add(Encounter::new(Key::pool(group, round, position), self.best_of, pair.map(Source::Entry)))?;
                }
            }
        }
        Ok(())
    }

    fn refresh(&self, board: &mut Board) -> Result<()> {
        board.settle_all(true, |_, _| None)?;
        if self.void_all {
            board.update_all(|journal, encounter| {
                let void = encounter.present().any(|seed| journal.is_withdrawn(seed));
                if void && !journal.results.contains_key(&encounter.key) {
                    encounter.reset(State::Cancelled);
                }
            });
        }
        Ok(())
    }

    fn standings(&self, board: &Board) -> Vec<GroupStanding> {
        let mut standings = Vec::new();
        for (group, pool) in (1..).zip(&board.pools) {
            let counted: Vec<&Encounter> = board
                .encounters()
                .iter()
                .filter(|e| e.key.group == group && e.state.is_completed() && !self.is_void(board, e))
                .collect();
            let tallies = self.league.tally(board.count, &counted);
            let mut entries = pool.clone();
            entries.sort_unstable();
            let (last, ranked): (Vec<Seed>, Vec<Seed>) =
                entries.into_iter().partition(|&seed| self.void_all && board.journal.is_withdrawn(seed));
            let ranked = self.league.order(ranked, &counted, &tallies);
            let rows = (1..)
                .zip(ranked.into_iter().chain(last))
                .map(|(rank, seed)| Row { rank, seed, status: None, placement: None, stats: tallies[seed.index()].stats() })
                .collect();
            standings.push(GroupStanding { group, rows });
        }
        standings
    }

    fn qualifiers(&self, board: &Board, rule: &Qualification) -> Result<Vec<Seed>> {
        rule.select(&candidates(board, self.standings(board)))
    }
}

/// Groupes classés, sans les participants retirés.
pub(crate) fn candidates(board: &Board, standings: Vec<GroupStanding>) -> Vec<(u32, Vec<Candidate>)> {
    let value = |stat: Option<i64>| stat.unwrap_or(0);
    standings
        .into_iter()
        .map(|standing| {
            let rows = standing.rows.into_iter().filter(|row| !board.journal.is_withdrawn(row.seed));
            let candidates = rows.map(|Row { seed, stats, .. }| Candidate {
                seed,
                played: value(stats.played),
                ratios: [value(stats.points), value(stats.game_diff), value(stats.score_diff)],
            });
            (standing.group, candidates.collect())
        })
        .collect()
}
