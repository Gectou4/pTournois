use crate::encounter::Outcome;
use crate::error::{EngineError, Result, ensure};
use crate::rules::{Decision, MatchRules};

/// Résultat saisi pour une rencontre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchResult {
    /// Une liste par manche, une valeur par place ; `None` : non classé.
    Played(Vec<Vec<Option<i64>>>),
    /// Numéros des places forfaites, à partir de 1.
    Forfeit(Vec<u32>),
}

/// Lecture d'un duel : son issue et ce qui compte au classement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Score {
    pub outcome: Outcome,
    pub score: [i64; 2],
    /// Indice de la place gagnante, 0 ou 1.
    pub winner: Option<usize>,
    pub game_diff: [i64; 2],
    /// Sommes des scores, de signe inversé quand le plus petit gagne.
    pub totals: [i64; 2],
}

impl Score {
    pub fn of(rules: MatchRules, best_of: u32, result: &MatchResult, draw_allowed: bool) -> Result<Self> {
        let need = i64::from(if best_of.is_multiple_of(2) { best_of } else { best_of / 2 + 1 });
        match result {
            MatchResult::Forfeit(slots) => Self::forfeit(slots, need),
            MatchResult::Played(games) => Self::played(rules, best_of, need, games, draw_allowed),
        }
    }

    fn forfeit(slots: &[u32], need: i64) -> Result<Self> {
        let (score, winner) = match slots {
            [1, 2] | [2, 1] => {
                return Ok(Self {
                    outcome: Outcome::DoubleForfeit,
                    score: [0; 2],
                    winner: None,
                    game_diff: [0; 2],
                    totals: [0; 2],
                });
            }
            [1] => ([0, need], 1),
            [2] => ([need, 0], 0),
            _ => return Err(EngineError::InvalidResult),
        };
        Ok(Self {
            outcome: Outcome::Forfeit,
            score,
            winner: Some(winner),
            game_diff: [score[0] - score[1], score[1] - score[0]],
            totals: [0; 2],
        })
    }

    fn played(rules: MatchRules, best_of: u32, need: i64, games: &[Vec<Option<i64>>], draw_allowed: bool) -> Result<Self> {
        let sign = if rules.unit.lowest_wins() { -1 } else { 1 };
        let early_stop = rules.decision == Decision::Games && !best_of.is_multiple_of(2);
        let mut won = [0_i64; 2];
        let mut totals = [0_i64; 2];
        let leader = |values: [i64; 2]| match values[0].cmp(&values[1]) {
            std::cmp::Ordering::Greater => Some(0),
            std::cmp::Ordering::Less => Some(1),
            std::cmp::Ordering::Equal => None,
        };
        let winner = |won: [i64; 2], totals: [i64; 2]| match rules.decision {
            Decision::Games => leader(won),
            Decision::Aggregate => leader(totals),
            Decision::GamesThenAggregate => leader(won).or_else(|| leader(totals)),
        };
        ensure(!games.is_empty(), EngineError::InvalidResult)?;
        for (i, game) in games.iter().enumerate() {
            let &[Some(a), Some(b)] = game.as_slice() else {
                return Err(EngineError::InvalidResult);
            };
            if early_stop {
                ensure(won[0].max(won[1]) < need && a != b, EngineError::InvalidResult)?;
            } else if i >= best_of as usize {
                // Manche décisive : seulement si l'égalité est interdite et persiste.
                ensure(!draw_allowed && winner(won, totals).is_none(), EngineError::InvalidResult)?;
            }
            let values = [sign * a, sign * b];
            totals[0] += values[0];
            totals[1] += values[1];
            if let Some(side) = leader(values) {
                won[side] += 1;
            }
        }
        let complete = if early_stop { won[0].max(won[1]) == need } else { games.len() >= best_of as usize };
        ensure(complete, EngineError::InvalidResult)?;
        let winner = winner(won, totals);
        ensure(winner.is_some() || draw_allowed, EngineError::DrawNotAllowed)?;
        Ok(Self {
            outcome: Outcome::Played,
            score: if rules.decision == Decision::Aggregate { totals.map(|total| sign * total) } else { won },
            winner,
            game_diff: [won[0] - won[1], won[1] - won[0]],
            totals,
        })
    }
}
