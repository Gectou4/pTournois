use std::collections::BTreeMap;

use crate::board::Board;
use crate::config::FfaConfig;
use crate::encounter::{Encounter, GroupKind, Key, Outcome, Source, State};
use crate::error::{EngineError, Result, ensure};
use crate::qualification::{Candidate, Qualification};
use crate::ranking::{self, Criterion};
use crate::score::MatchResult;
use crate::seeding::{Seed, serpentine};
use crate::stage::Format;
use crate::standing::{GroupStanding, Row, Stats};

const MINIMUM: usize = 2;
const MAXIMUM: usize = 256;

/// Manches FFA à points (`formats/ffa-points.md`).
#[derive(Debug)]
pub(crate) struct Ffa {
    config: FfaConfig,
}

/// Bilan d'un participant dans un heat.
#[derive(Clone, Debug)]
struct Line {
    seed: Seed,
    points: i64,
    /// Nombre d'arrivées à chaque place, de la première à la dernière.
    places: Vec<i64>,
    last: usize,
}

/// Heat classé, du premier au dernier.
struct Heat<'a> {
    encounter: &'a Encounter,
    lines: Vec<Line>,
}

impl Heat<'_> {
    fn ranked(&self) -> impl Iterator<Item = (u32, &Line)> {
        (1..).zip(&self.lines)
    }
}

impl Ffa {
    pub fn new(config: &FfaConfig, count: usize) -> Result<Self> {
        ensure(count >= MINIMUM, EngineError::NotEnoughEntries)?;
        ensure(count <= MAXIMUM, EngineError::InvalidConfig)?;
        Ok(Self { config: config.clone() })
    }

    /// Classe chaque heat. Ils viennent par tour : les points reportés sont connus à temps.
    fn heats<'a>(&self, board: &'a Board) -> Vec<Heat<'a>> {
        let mut carried: BTreeMap<Seed, i64> = BTreeMap::new();
        let mut heats = Vec::with_capacity(board.encounters().len());
        for encounter in board.encounters() {
            let lines = self.rank(board, encounter, &carried);
            if self.config.carry_points {
                carried.extend(lines.iter().map(|line| (line.seed, line.points)));
            }
            heats.push(Heat { encounter, lines });
        }
        heats
    }

    fn rank(&self, board: &Board, heat: &Encounter, carried: &BTreeMap<Seed, i64>) -> Vec<Line> {
        let entries: Vec<Seed> = heat.present().collect();
        let count = entries.len();
        let mut lines: Vec<Line> = entries
            .iter()
            .map(|seed| Line { seed: *seed, points: carried.get(seed).copied().unwrap_or(0), places: vec![0; count], last: 0 })
            .collect();
        let games = match board.journal.results.get(&heat.key) {
            Some(MatchResult::Played(games)) => games.as_slice(),
            Some(MatchResult::Forfeit(_)) | None => &[],
        };
        let lowest_wins = board.journal.rules.unit.lowest_wins();
        for game in games {
            // Un participant retiré avant la fin du heat est non classé partout.
            let values: Vec<Option<i64>> = entries
                .iter()
                .enumerate()
                .map(|(i, &seed)| game.get(i).copied().flatten().filter(|_| !board.journal.is_gone(seed, heat.key)))
                .collect();
            for (line, value) in lines.iter_mut().zip(&values) {
                let Some(value) = value else {
                    line.last = count + 1;
                    continue;
                };
                let better =
                    values.iter().flatten().filter(|&other| if lowest_wins { other < value } else { other > value }).count();
                line.points += self.config.points_table.get(better).copied().unwrap_or(0);
                line.places[better] += 1;
                line.last = better + 1;
            }
        }
        let value = |i: usize, criterion| match criterion {
            Criterion::Points => vec![lines[i].points],
            Criterion::Countback => lines[i].places.clone(),
            Criterion::LastGame => vec![-i64::try_from(lines[i].last).unwrap_or(i64::MAX)],
            // Refusés par la configuration.
            _ => Vec::new(),
        };
        let order = ranking::order((0..count).collect(), &self.config.tie_breakers, &value, &|_| None);
        order.into_iter().map(|i| lines[i].clone()).collect()
    }

    /// Qualifiés du tour en cours.
    fn next_entries(&self, board: &Board) -> Result<Vec<Seed>> {
        let current = board.round();
        let Some(round) = self.config.rounds.get((current as usize).wrapping_sub(1)) else {
            return Ok(Vec::new());
        };
        let groups: Vec<(u32, Vec<Candidate>)> = self
            .heats(board)
            .into_iter()
            .filter(|heat| heat.encounter.key.round == current)
            .map(|heat| {
                let lines = heat.lines.iter().filter(|line| !board.journal.is_withdrawn(line.seed));
                let candidates = lines.map(|line| Candidate {
                    seed: line.seed,
                    played: heat.encounter.best_of.into(),
                    ratios: [line.points, line.places.first().copied().unwrap_or(0), 0],
                });
                (heat.encounter.key.position, candidates.collect())
            })
            .collect();
        let rule = Qualification {
            per_group: round.advance_per_heat.unwrap_or(0),
            best_next: round.best_next,
            ..Qualification::default()
        };
        rule.select(&groups)
    }
}

impl Format for Ffa {
    fn build(&self, board: &mut Board) -> Result<()> {
        ensure(board.round_done(), EngineError::RoundNotComplete)?;
        ensure(!self.is_complete(board), EngineError::StageComplete)?;
        let current = board.round();
        let entries = if current == 0 { board.remaining() } else { self.next_entries(board)? };
        let round = self.config.rounds.get(current as usize).ok_or(EngineError::StageComplete)?;
        let heats = entries.len().div_ceil(self.config.heat_size(round) as usize);
        for (position, heat) in (1..).zip(serpentine(entries, heats)) {
            let key = Key::new(GroupKind::Ffa, current + 1, position);
            board.add(Encounter::new(key, round.games, heat.into_iter().map(Source::Entry)))?;
        }
        Ok(())
    }

    fn refresh(&self, board: &mut Board) -> Result<()> {
        let ranked: BTreeMap<Key, BTreeMap<Seed, (u32, i64)>> = self
            .heats(board)
            .iter()
            .map(|heat| (heat.encounter.key, heat.ranked().map(|(rank, line)| (line.seed, (rank, line.points))).collect()))
            .collect();
        board.update_all(|journal, heat| {
            if !journal.results.contains_key(&heat.key) {
                heat.reset(State::Ready);
                return;
            }
            heat.reset(State::Completed(Outcome::Played));
            for slot in &mut heat.slots {
                let line = slot.occupant.entry().and_then(|seed| ranked.get(&heat.key)?.get(&seed));
                if let Some(&(rank, points)) = line {
                    slot.score = Some(points);
                    slot.rank = Some(rank);
                    if rank == 1 {
                        heat.winner = slot.occupant;
                    }
                }
            }
        });
        Ok(())
    }

    fn check_result(&self, _board: &Board, heat: &Encounter, result: &MatchResult) -> Result<()> {
        let complete = matches!(result, MatchResult::Played(games)
            if games.len() == heat.best_of as usize && games.iter().all(|game| game.len() == heat.slots.len()));
        ensure(complete, EngineError::InvalidResult)
    }

    fn check_correction(&self, board: &Board, heat: &Encounter) -> Result<()> {
        ensure(heat.key.round == board.round(), EngineError::DownstreamStarted)
    }

    fn is_complete(&self, board: &Board) -> bool {
        let round = board.round() as usize;
        round > 0
            && board.round_done()
            && (round == self.config.rounds.len() || self.next_entries(board).is_ok_and(|entries| entries.is_empty()))
    }

    fn standings(&self, board: &Board) -> Vec<GroupStanding> {
        // Le tour le plus avancé remplace les précédents.
        let mut best: BTreeMap<Seed, (u32, u32, i64, i64, i64)> = BTreeMap::new();
        for heat in self.heats(board) {
            let round = heat.encounter.key.round;
            if round == 1 || heat.encounter.state.is_completed() {
                for (rank, line) in heat.ranked() {
                    let wins = line.places.first().copied().unwrap_or(0);
                    best.insert(line.seed, (round, rank, line.points, wins, heat.encounter.best_of.into()));
                }
            }
        }
        let mut lines: Vec<_> = best.into_iter().collect();
        lines.sort_by(|(_, a), (_, b)| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then((b.2 * a.4).cmp(&(a.2 * b.4))));
        let rows = (1..)
            .zip(lines)
            .map(|(rank, (seed, (round, heat_rank, points, wins, _)))| Row {
                rank,
                seed,
                status: None,
                placement: None,
                stats: Stats {
                    round: Some(round.into()),
                    heat_rank: Some(heat_rank.into()),
                    points: Some(points),
                    wins: Some(wins),
                    ..Stats::default()
                },
            })
            .collect();
        vec![GroupStanding { group: 1, rows }]
    }

    fn qualifiers(&self, board: &Board, rule: &Qualification) -> Result<Vec<Seed>> {
        ensure(rule.best_next == 0, EngineError::InvalidConfig)?;
        let rows = self.standings(board).into_iter().flat_map(|standing| standing.rows);
        let present = rows.map(|row| row.seed).filter(|&seed| !board.journal.is_withdrawn(seed));
        Ok(present.take(rule.per_group as usize).collect())
    }
}
