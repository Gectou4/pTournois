use crate::board::Board;
use crate::config::{DoubleEliminationConfig, GrandFinal};
use crate::elimination::{Series, Tree, first_side_won};
use crate::encounter::{Encounter, GroupKind, Key, Occupant, Outcome, Source, State};
use crate::error::{EngineError, Result, ensure};
use crate::rules::MatchRules;

const GRAND_FINAL: Key = Key::new(GroupKind::Final, 1, 1);
const RESET: Key = Key::new(GroupKind::Final, 2, 1);

/// Double élimination, éventuellement partielle (`formats/double-elimination.md`).
#[derive(Debug)]
pub(crate) struct DoubleElimination {
    series: Series,
    losers_from: u32,
    reset: bool,
}

impl DoubleElimination {
    pub fn new(config: &DoubleEliminationConfig, rules: MatchRules) -> Self {
        Self {
            series: Series::new(config.best_of, &config.best_of_overrides, rules),
            losers_from: config.losers_from_round,
            reset: config.grand_final == GrandFinal::Reset,
        }
    }
}

/// Place d'arrivée du perdant du match `i` d'un tour de `count` matchs (ADR 0003).
const fn arrival(step: u32, i: u32, count: u32) -> u32 {
    if count == 1 {
        return 1;
    }
    let half = count / 2;
    match step % 4 {
        0 => i,
        1 => count + 1 - i,
        2 if i <= half => i + half,
        2 => i - half,
        _ if i <= half => half + 1 - i,
        _ => 3 * half + 1 - i,
    }
}

impl Tree for DoubleElimination {
    const LIMITS: (usize, usize, usize) = (3, 128, 4);

    fn series(&self) -> &Series {
        &self.series
    }

    fn build_rest(&self, board: &mut Board, rounds: u32) -> Result<()> {
        let from = self.losers_from;
        ensure(from < rounds, EngineError::InvalidConfig)?;
        let last = 2 * (rounds - from);
        let losers = |round, position| Key::new(GroupKind::Losers, round, position);
        let winner = |round, position| Source::Winner(losers(round, position));
        for step in 0..=rounds - from {
            let round = from + step;
            let count = 1 << (rounds - round);
            // Perdant du tableau principal attendu à chaque place.
            let mut arrivals = vec![Source::Empty; count as usize + 1];
            for i in 1..=count {
                arrivals[arrival(step, i, count) as usize] = Source::Loser(Key::new(GroupKind::Winners, round, i));
            }
            if step == 0 {
                for (position, &pair) in (1..).zip(arrivals[1..].as_chunks::<2>().0) {
                    self.series.add(board, losers(1, position), last, pair)?;
                }
                continue;
            }
            let major = 2 * step;
            if step > 1 {
                for position in 1..=count {
                    let sources = [winner(major - 2, 2 * position - 1), winner(major - 2, 2 * position)];
                    self.series.add(board, losers(major - 1, position), last, sources)?;
                }
            }
            for position in 1..=count {
                let sources = [arrivals[position as usize], winner(major - 1, position)];
                self.series.add(board, losers(major, position), last, sources)?;
            }
        }
        let finals = if self.reset { 2 } else { 1 };
        let champion = Source::Winner(Key::new(GroupKind::Winners, rounds, 1));
        self.series.add(board, GRAND_FINAL, finals, [champion, winner(last, 1)])?;
        if self.reset {
            self.series.add(board, RESET, finals, [Source::Loser(GRAND_FINAL), Source::Winner(GRAND_FINAL)])?;
        }
        Ok(())
    }

    /// La seconde finale n'a lieu que si l'invaincu perd la première.
    fn after_refresh(&self, board: &mut Board) {
        let Some(first) = board.get(GRAND_FINAL).filter(|first| first.state.is_over()) else {
            return;
        };
        let contested = matches!(first.state, State::Completed(Outcome::Played | Outcome::Forfeit)) && !first_side_won(first);
        if !contested && let Some(reset) = board.get_mut(RESET) {
            reset.reset(State::Cancelled);
            for slot in &mut reset.slots {
                slot.occupant = Occupant::Empty;
            }
        }
    }

    fn is_final(&self, key: Key, _rounds: u32) -> bool {
        key.kind == GroupKind::Final
    }

    fn exit_level(&self, board: &Board, encounter: &Encounter, _rounds: u32) -> Option<u32> {
        let round = encounter.key.round;
        match encounter.key.kind {
            GroupKind::Final => {
                let replayed = round == 1 && board.get(RESET).is_some_and(|reset| reset.state != State::Cancelled);
                (!replayed).then_some(1000)
            }
            GroupKind::Losers => Some(100 + round),
            _ if round < self.losers_from => Some(round),
            // Aurait rejoint le tableau des perdants à ce tour.
            _ if encounter.state == State::Completed(Outcome::DoubleForfeit) => {
                Some(100 + (2 * (round - self.losers_from)).max(1))
            }
            _ => None,
        }
    }
}
