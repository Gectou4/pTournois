use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::config::LadderConfig;
use crate::encounter::{Key, Outcome};
use crate::error::{EngineError, Result, ensure};
use crate::qualification::Qualification;
use crate::rules::MatchRules;
use crate::score::{MatchResult, Score};
use crate::seeding::Seed;

const MICROS_PER_DAY: i64 = 86_400_000_000;

/// Rencontre terminée d'un ladder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duel {
    pub entries: [Seed; 2],
    pub result: MatchResult,
    /// En microsecondes depuis l'époque Unix, comme toutes les dates du ladder.
    pub completed_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LadderRow {
    pub seed: Seed,
    pub rating: i64,
    pub wins: i64,
    pub draws: i64,
    pub losses: i64,
    pub last_played_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LadderStanding {
    /// Classement affiché.
    pub rows: Vec<LadderRow>,
    /// Participants inactifs ou retirés, dans l'ordre des cotes.
    pub inactive: Vec<LadderRow>,
}

/// Classement permanent (`formats/ladder.md`). Les cotes viennent du rejeu des rencontres, dans
/// l'ordre de leur validation.
#[derive(Clone, Debug)]
pub struct Ladder {
    config: LadderConfig,
    rules: MatchRules,
    /// Cote de départ de chaque participant, par ordre d'inscription.
    initial: Vec<i64>,
    /// `None` : rencontre annulée, dont la position est conservée.
    duels: Vec<(Key, Option<Duel>)>,
    closed: bool,
}

/// Variation entière de la cote de A ; B reçoit l'opposé (ADR 0006).
///
/// `half_points` vaut 2 si A gagne, 1 pour un nul, 0 sinon. L'ordre des opérations fait partie du contrat.
#[must_use]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn elo_delta(rating_a: i64, rating_b: i64, half_points: u8, k_factor: i64, max_diff: i64) -> i64 {
    let diff = (rating_b - rating_a).clamp(-max_diff, max_diff);
    let expected = 1.0 / (1.0 + 10_f64.powf(diff as f64 / 400.0));
    let raw = k_factor as f64 * (f64::from(half_points) / 2.0 - expected);
    let rounded = (raw.abs() + 0.5).floor() as i64;
    if raw < 0.0 { -rounded } else { rounded }
}

impl Ladder {
    #[must_use]
    pub const fn new(config: LadderConfig, rules: MatchRules, initial: Vec<i64>) -> Self {
        Self { config, rules, initial, duels: Vec::new(), closed: false }
    }

    /// Ajoute une rencontre à la suite, ou corrige celle de même clé à sa position d'origine.
    pub fn record(&mut self, key: Key, duel: Option<Duel>) -> Result<Vec<LadderRow>> {
        ensure(!self.closed, EngineError::StageComplete)?;
        if let Some(Duel { entries: [a, b], .. }) = &duel {
            ensure(a != b && a.max(b).index() < self.initial.len(), EngineError::InvalidResult)?;
        }
        let mut duels = self.duels.clone();
        match duels.iter_mut().find(|(known, _)| *known == key) {
            Some((_, slot)) => *slot = duel,
            None => duels.push((key, duel)),
        }
        let rows = self.replay(&duels)?;
        self.duels = duels;
        Ok(rows)
    }

    /// Reprend toutes les rencontres d'un coup, dans l'ordre de leur validation.
    pub fn load(&mut self, duels: Vec<(Key, Option<Duel>)>) -> Result<Vec<LadderRow>> {
        let known = |seed: Seed| seed.index() < self.initial.len();
        ensure(
            duels.iter().filter_map(|(_, duel)| duel.as_ref()).all(|duel| duel.entries.into_iter().all(known)),
            EngineError::InvalidResult,
        )?;
        let rows = self.replay(&duels)?;
        self.duels = duels;
        Ok(rows)
    }

    /// Cotes de tous les participants, par ordre d'inscription.
    pub fn ratings(&self) -> Result<Vec<LadderRow>> {
        self.replay(&self.duels)
    }

    pub const fn close(&mut self) {
        self.closed = true;
    }

    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.closed
    }

    fn replay(&self, duels: &[(Key, Option<Duel>)]) -> Result<Vec<LadderRow>> {
        let row =
            |(i, &rating)| LadderRow { seed: Seed::from_index(i), rating, wins: 0, draws: 0, losses: 0, last_played_at: None };
        let mut rows: Vec<LadderRow> = self.initial.iter().enumerate().map(row).collect();
        for duel in duels.iter().filter_map(|(_, duel)| duel.as_ref()) {
            let score = Score::of(self.rules, self.rules.best_of, &duel.result, true)?;
            let [a, b] = duel.entries.map(Seed::index);
            for i in [a, b] {
                rows[i].last_played_at = rows[i].last_played_at.max(Some(duel.completed_at));
            }
            if score.outcome == Outcome::DoubleForfeit {
                continue;
            }
            let half_points = match score.winner {
                Some(0) => 2,
                Some(_) => 0,
                None => 1,
            };
            let delta = elo_delta(rows[a].rating, rows[b].rating, half_points, self.config.k_factor, self.config.max_diff);
            for (i, delta, points) in [(a, delta, half_points), (b, -delta, 2 - half_points)] {
                let row = &mut rows[i];
                row.rating += delta;
                *match points {
                    2 => &mut row.wins,
                    1 => &mut row.draws,
                    _ => &mut row.losses,
                } += 1;
            }
        }
        Ok(rows)
    }

    /// Classement à une date donnée ; `joined_at` suit l'ordre d'inscription.
    pub fn standings(&self, as_of: i64, joined_at: &[i64], withdrawn: &BTreeSet<Seed>) -> Result<LadderStanding> {
        let mut rows = self.ratings()?;
        rows.sort_by_key(|row| (Reverse(row.rating), Reverse(row.wins), row.losses, row.seed));
        let is_idle = |row: &LadderRow| {
            let since = row.last_played_at.or_else(|| joined_at.get(row.seed.index()).copied()).unwrap_or(as_of);
            self.config.inactivity_days.is_some_and(|days| as_of - since >= i64::from(days) * MICROS_PER_DAY)
        };
        let (inactive, rows) = rows.into_iter().partition(|row| is_idle(row) || withdrawn.contains(&row.seed));
        Ok(LadderStanding { rows, inactive })
    }

    /// Les premiers participants actifs, après clôture.
    pub fn qualifiers(
        &self,
        rule: &Qualification,
        as_of: i64,
        joined_at: &[i64],
        withdrawn: &BTreeSet<Seed>,
    ) -> Result<Vec<Seed>> {
        ensure(self.closed, EngineError::StageNotComplete)?;
        let standing = self.standings(as_of, joined_at, withdrawn)?;
        Ok(standing.rows.into_iter().take(rule.per_group as usize).map(|row| row.seed).collect())
    }
}
