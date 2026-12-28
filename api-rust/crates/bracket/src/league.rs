use std::collections::BTreeSet;

use crate::config::Points;
use crate::encounter::{Encounter, Occupant, Outcome};
use crate::ranking::{self, Criterion};
use crate::seeding::Seed;
use crate::standing::Stats;

/// Bilan d'un participant dans un ensemble de duels.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    pub played: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub points: i64,
    pub game_diff: i64,
    pub score_diff: i64,
    pub score_for: i64,
    pub buchholz: i64,
}

impl Tally {
    /// Valeur d'un critère ; plus grand signifie meilleur.
    fn criterion(&self, criterion: Criterion) -> i64 {
        match criterion {
            Criterion::Points => self.points,
            Criterion::GameDiff => self.game_diff,
            Criterion::ScoreDiff => self.score_diff,
            Criterion::ScoreFor => self.score_for,
            Criterion::Wins => self.wins,
            Criterion::Losses => -self.losses,
            Criterion::Buchholz => self.buchholz,
            // Calculé par bloc, ou réservé au FFA et refusé par la configuration.
            Criterion::HeadToHead | Criterion::Countback | Criterion::LastGame => 0,
        }
    }

    pub fn stats(&self) -> Stats {
        Stats {
            played: Some(self.played),
            wins: Some(self.wins),
            draws: Some(self.draws),
            losses: Some(self.losses),
            points: Some(self.points),
            game_diff: Some(self.game_diff),
            score_diff: Some(self.score_diff),
            ..Stats::default()
        }
    }
}

/// Classement aux points, commun aux poules et au suisse.
#[derive(Clone, Debug)]
pub(crate) struct League {
    pub points: Points,
    pub tie_breakers: Vec<Criterion>,
}

impl League {
    /// Bilans de tous les participants de l'étape, par seed, dans ces duels terminés.
    pub fn tally(&self, count: usize, encounters: &[&Encounter]) -> Vec<Tally> {
        let mut tallies = vec![Tally::default(); count];
        for encounter in encounters {
            for (i, slot) in encounter.slots.iter().enumerate().take(2) {
                let Some(tally) = slot.occupant.entry().and_then(|seed| tallies.get_mut(seed.index())) else {
                    continue;
                };
                let outcome = encounter.state.outcome();
                if outcome == Some(Outcome::Bye) {
                    tally.wins += 1;
                    tally.points += self.points.win;
                    continue;
                }
                tally.played += 1;
                tally.game_diff += encounter.game_diff[i];
                tally.score_diff += encounter.totals[i] - encounter.totals[1 - i];
                tally.score_for += encounter.totals[i];
                if encounter.winner == slot.occupant {
                    tally.wins += 1;
                    tally.points += self.points.win;
                } else if encounter.winner == Occupant::Unknown {
                    tally.draws += 1;
                    tally.points += self.points.draw;
                } else {
                    tally.losses += 1;
                    tally.points += if outcome == Some(Outcome::Played) { self.points.loss } else { self.points.forfeit };
                }
            }
        }
        tallies
    }

    /// Classe des participants donnés par seed croissant.
    pub fn order(&self, entries: Vec<Seed>, encounters: &[&Encounter], tallies: &[Tally]) -> Vec<Seed> {
        let head_to_head = |block: &[Seed]| {
            let members: BTreeSet<Seed> = block.iter().copied().collect();
            let mut pairs = BTreeSet::new();
            let mut inside = Vec::new();
            for encounter in encounters {
                if let [Occupant::Entry(a), Occupant::Entry(b)] = encounter.sides()
                    && members.contains(&a)
                    && members.contains(&b)
                {
                    pairs.insert((a.min(b), a.max(b)));
                    inside.push(*encounter);
                }
            }
            // Ignoré si une paire du bloc ne s'est pas rencontrée.
            if pairs.len() < block.len() * (block.len() - 1) / 2 {
                return None;
            }
            let tallies = self.tally(tallies.len(), &inside);
            Some(block.iter().map(|seed| tallies[seed.index()].points).collect())
        };
        ranking::order(
            entries,
            &self.tie_breakers,
            &|seed: Seed, criterion| tallies[seed.index()].criterion(criterion),
            &head_to_head,
        )
    }
}
