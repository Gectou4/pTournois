use std::collections::{BTreeMap, BTreeSet};

use crate::encounter::{Encounter, Key, Occupant, Outcome, State};
use crate::error::{EngineError, Result, ensure};
use crate::rules::MatchRules;
use crate::score::{MatchResult, Score};
use crate::seeding::Seed;

/// Ce qui a été décidé de l'extérieur : résultats et retraits. Le reste s'en déduit.
#[derive(Clone, Debug)]
pub(crate) struct Journal {
    pub rules: MatchRules,
    pub results: BTreeMap<Key, MatchResult>,
    /// Par participant retiré, rencontres déjà terminées à cet instant : elles restent acquises.
    pub withdrawn: BTreeMap<Seed, BTreeSet<Key>>,
}

impl Journal {
    /// Le participant s'est retiré avant la fin de cette rencontre.
    pub fn is_gone(&self, seed: Seed, key: Key) -> bool {
        self.withdrawn.get(&seed).is_some_and(|over| !over.contains(&key))
    }

    pub fn is_withdrawn(&self, seed: Seed) -> bool {
        self.withdrawn.contains_key(&seed)
    }

    /// Calcule l'état d'un duel à partir de ses places, des retraits et des résultats.
    pub fn settle(&self, encounter: &mut Encounter, draw_allowed: bool) -> Result<()> {
        encounter.reset(State::Pending);
        let sides = encounter.sides();
        let (a, b) = match sides {
            [Occupant::Unknown, _] | [_, Occupant::Unknown] => return Ok(()),
            [Occupant::Empty, Occupant::Empty] => {
                encounter.state = State::Cancelled;
                encounter.winner = Occupant::Empty;
                encounter.loser = Occupant::Empty;
                return Ok(());
            }
            [Occupant::Entry(present), Occupant::Empty] | [Occupant::Empty, Occupant::Entry(present)] => {
                let gone = self.is_gone(present, encounter.key);
                encounter.state = State::Completed(if gone { Outcome::DoubleForfeit } else { Outcome::Bye });
                encounter.winner = if gone { Occupant::Empty } else { Occupant::Entry(present) };
                encounter.loser = Occupant::Empty;
                return Ok(());
            }
            [Occupant::Entry(a), Occupant::Entry(b)] => (a, b),
        };
        let withdrawal = || {
            let gone: Vec<u32> = [(1, a), (2, b)]
                .into_iter()
                .filter(|&(_, seed)| self.is_gone(seed, encounter.key))
                .map(|(slot, _)| slot)
                .collect();
            (!gone.is_empty()).then_some(MatchResult::Forfeit(gone))
        };
        let Some(result) = self.results.get(&encounter.key).cloned().or_else(withdrawal) else {
            encounter.state = State::Ready;
            return Ok(());
        };
        let score = Score::of(self.rules, encounter.best_of, &result, draw_allowed)?;
        encounter.state = State::Completed(score.outcome);
        encounter.game_diff = score.game_diff;
        encounter.totals = score.totals;
        for (slot, value) in encounter.slots.iter_mut().zip(score.score) {
            slot.score = Some(value);
        }
        if let Some(winner) = score.winner {
            encounter.winner = sides[winner];
            encounter.loser = sides[1 - winner];
        } else if score.outcome == Outcome::DoubleForfeit {
            encounter.winner = Occupant::Empty;
            encounter.loser = Occupant::Empty;
        }
        Ok(())
    }
}

/// État d'une étape : effectif, rencontres et journal.
#[derive(Clone, Debug)]
pub(crate) struct Board {
    pub count: usize,
    pub journal: Journal,
    pub pools: Vec<Vec<Seed>>,
    /// Dans l'ordre de génération, sources avant dépendances.
    encounters: Vec<Encounter>,
    index: BTreeMap<Key, usize>,
}

impl Board {
    pub const fn new(count: usize, rules: MatchRules) -> Self {
        Self {
            count,
            journal: Journal { rules, results: BTreeMap::new(), withdrawn: BTreeMap::new() },
            pools: Vec::new(),
            encounters: Vec::new(),
            index: BTreeMap::new(),
        }
    }

    pub fn encounters(&self) -> &[Encounter] {
        &self.encounters
    }

    pub fn get(&self, key: Key) -> Option<&Encounter> {
        self.index.get(&key).map(|&i| &self.encounters[i])
    }

    pub fn get_mut(&mut self, key: Key) -> Option<&mut Encounter> {
        self.index.get(&key).map(|&i| &mut self.encounters[i])
    }

    pub fn add(&mut self, encounter: Encounter) -> Result<()> {
        ensure(encounter.best_of >= 1, EngineError::InvalidConfig)?;
        self.index.insert(encounter.key, self.encounters.len());
        self.encounters.push(encounter);
        Ok(())
    }

    /// Recalcule chaque rencontre dans l'ordre ; `prepare` peut d'abord déduire l'occupant d'une place
    /// des rencontres déjà recalculées.
    pub fn settle_all(&mut self, draw_allowed: bool, prepare: impl Fn(&Self, usize) -> Option<Vec<Occupant>>) -> Result<()> {
        for i in 0..self.encounters.len() {
            if let Some(occupants) = prepare(self, i) {
                for (slot, occupant) in self.encounters[i].slots.iter_mut().zip(occupants) {
                    slot.occupant = occupant;
                }
            }
            self.journal.settle(&mut self.encounters[i], draw_allowed)?;
        }
        Ok(())
    }

    pub fn update_all(&mut self, mut update: impl FnMut(&Journal, &mut Encounter)) {
        for encounter in &mut self.encounters {
            update(&self.journal, encounter);
        }
    }

    /// Participants non retirés, par seed.
    pub fn remaining(&self) -> Vec<Seed> {
        Seed::all(self.count).filter(|&seed| !self.journal.is_withdrawn(seed)).collect()
    }

    /// Dernier tour créé ; 0 avant la génération.
    pub fn round(&self) -> u32 {
        self.encounters.iter().map(|encounter| encounter.key.round).max().unwrap_or(0)
    }

    pub fn is_over(&self) -> bool {
        !self.encounters.is_empty() && self.encounters.iter().all(|encounter| encounter.state.is_over())
    }

    pub fn round_done(&self) -> bool {
        self.encounters.iter().all(|encounter| encounter.state.is_completed())
    }
}
