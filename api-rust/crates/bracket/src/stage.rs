use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use crate::board::Board;
use crate::config::StageConfig;
use crate::double_elimination::DoubleElimination;
use crate::elimination::{Elimination, SingleElimination};
use crate::encounter::{Encounter, Key, Occupant, Slot, Source, State};
use crate::error::{EngineError, Result, ensure};
use crate::ffa::Ffa;
use crate::qualification::Qualification;
use crate::round_robin::RoundRobin;
use crate::rules::MatchRules;
use crate::score::{MatchResult, Score};
use crate::seeding::Seed;
use crate::standing::GroupStanding;
use crate::swiss::Swiss;

/// Ce qui distingue un format. Il ne garde que sa configuration : tout l'état est dans le [`Board`].
pub(crate) trait Format: Debug + Send + Sync {
    /// Crée toutes les rencontres, ou celles du tour suivant.
    fn build(&self, board: &mut Board) -> Result<()>;

    /// Recalcule toutes les rencontres à partir du journal.
    fn refresh(&self, board: &mut Board) -> Result<()>;

    fn is_complete(&self, board: &Board) -> bool {
        board.is_over()
    }

    fn standings(&self, board: &Board) -> Vec<GroupStanding>;

    /// La règle a un sens pour ce format.
    fn accepts(&self, rule: &Qualification) -> bool {
        !rule.all_advanced
    }

    /// Appelée seulement quand l'étape est terminée.
    fn qualifiers(&self, board: &Board, rule: &Qualification) -> Result<Vec<Seed>>;

    fn draw_allowed(&self) -> bool {
        true
    }

    fn check_result(&self, board: &Board, encounter: &Encounter, result: &MatchResult) -> Result<()> {
        Score::of(board.journal.rules, encounter.best_of, result, self.draw_allowed()).map(|_| ())
    }

    /// Refuse de toucher à un résultat qui a déjà servi à la suite.
    fn check_correction(&self, _board: &Board, _encounter: &Encounter) -> Result<()> {
        Ok(())
    }

    /// Rencontres alimentées, même indirectement, par celle-ci.
    fn dependents(&self, _board: &Board, _key: Key) -> Vec<Key> {
        Vec::new()
    }

    /// Ordre dans lequel les rencontres relues se recalculent.
    fn sort(&self, mut encounters: Vec<Encounter>) -> std::result::Result<Vec<Encounter>, SnapshotError> {
        encounters.sort_by_key(|encounter| encounter.key);
        Ok(encounters)
    }
}

/// Tout ce qu'il faut conserver pour retrouver une étape sans la régénérer : un arbre importé garde
/// ainsi ses propres liens, et un suisse ses appariements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Rencontres à places vierges ; le moteur recalcule leur état.
    pub encounters: Vec<Encounter>,
    pub results: BTreeMap<Key, MatchResult>,
    /// Par participant retiré, rencontres déjà terminées à son retrait.
    pub withdrawn: BTreeMap<Seed, BTreeSet<Key>>,
    pub pools: Vec<Vec<Seed>>,
}

/// Instantané qui ne décrit pas une étape cohérente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    #[error("source inconnue ou cyclique : {0}")]
    Source(Key),
    #[error("la rencontre {0} désigne un participant étranger à l'étape")]
    Entry(Key),
    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// Étape à rencontres : poules, arbres, suisse ou FFA à points.
///
/// Une opération refusée laisse l'état intact. Celles qui réussissent rendent les rencontres
/// modifiées, dans l'ordre de génération.
#[derive(Debug)]
pub struct Stage {
    format: Box<dyn Format>,
    board: Board,
}

impl Stage {
    /// Étape vide pour des participants numérotés de 1 à `count`.
    pub fn new(config: &StageConfig, count: usize, rules: MatchRules) -> Result<Self> {
        let format: Box<dyn Format> = match config {
            StageConfig::RoundRobin(config) => Box::new(RoundRobin::new(config, rules)),
            StageConfig::SingleElimination(config) => Box::new(Elimination(SingleElimination::new(config, rules))),
            StageConfig::DoubleElimination(config) => Box::new(Elimination(DoubleElimination::new(config, rules))),
            StageConfig::Swiss(config) => Box::new(Swiss::new(config, count, rules)?),
            StageConfig::FfaPoints(config) => Box::new(Ffa::new(config, count)?),
            // Le ladder n'a pas de rencontres à générer : voir `Ladder`.
            StageConfig::Ladder(_) => return Err(EngineError::InvalidConfig),
        };
        Ok(Self { format, board: Board::new(count, rules) })
    }

    pub fn restore(
        config: &StageConfig,
        count: usize,
        rules: MatchRules,
        snapshot: Snapshot,
    ) -> std::result::Result<Self, SnapshotError> {
        let mut stage = Self::new(config, count, rules)?;
        for encounter in stage.format.sort(snapshot.encounters)? {
            let known = |slot: &Slot| !matches!(slot.source, Source::Entry(seed) if seed.index() >= count);
            if !encounter.slots.iter().all(known) {
                return Err(SnapshotError::Entry(encounter.key));
            }
            stage.board.add(encounter)?;
        }
        stage.board.journal.results = snapshot.results;
        stage.board.journal.withdrawn = snapshot.withdrawn;
        stage.board.pools = snapshot.pools;
        stage.format.refresh(&mut stage.board)?;
        Ok(stage)
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let blank = |encounter: &Encounter| {
            Encounter::new(encounter.key, encounter.best_of, encounter.slots.iter().map(|slot| slot.source))
        };
        Snapshot {
            encounters: self.board.encounters().iter().map(blank).collect(),
            results: self.board.journal.results.clone(),
            withdrawn: self.board.journal.withdrawn.clone(),
            pools: self.board.pools.clone(),
        }
    }

    /// Crée toutes les rencontres, ou celles du tour suivant, et les rend.
    pub fn generate(&mut self) -> Result<Vec<Encounter>> {
        let known = self.board.encounters().len();
        self.attempt(|format, board| format.build(board))?;
        Ok(self.board.encounters()[known..].to_vec())
    }

    /// Enregistre ou corrige un résultat.
    pub fn record(&mut self, key: Key, result: MatchResult) -> Result<Vec<Encounter>> {
        self.attempt(|format, board| {
            let encounter = board.get(key).ok_or(EngineError::MatchNotReady)?;
            let corrects = board.journal.results.contains_key(&key);
            ensure(corrects || encounter.state == State::Ready, EngineError::MatchNotReady)?;
            format.check_result(board, encounter, &result)?;
            if corrects {
                format.check_correction(board, encounter)?;
            }
            board.journal.results.insert(key, result);
            Ok(())
        })
    }

    /// Retire un participant : ses rencontres restantes deviennent des forfaits.
    pub fn withdraw(&mut self, seed: Seed) -> Result<Vec<Encounter>> {
        self.attempt(|_, board| {
            ensure(seed.index() < board.count && !board.journal.is_withdrawn(seed), EngineError::InvalidResult)?;
            let over =
                board.encounters().iter().filter(|encounter| encounter.state.is_over()).map(|encounter| encounter.key).collect();
            board.journal.withdrawn.insert(seed, over);
            Ok(())
        })
    }

    /// Efface un résultat enregistré, aux mêmes conditions qu'une correction.
    pub fn reopen(&mut self, key: Key) -> Result<Vec<Encounter>> {
        self.attempt(|format, board| {
            let encounter = board.get(key).ok_or(EngineError::MatchNotReady)?;
            ensure(board.journal.results.contains_key(&key), EngineError::MatchNotReady)?;
            format.check_correction(board, encounter)?;
            board.journal.results.remove(&key);
            // Une rencontre rouverte n'est plus acquise pour qui s'est retiré depuis.
            for over in board.journal.withdrawn.values_mut() {
                over.remove(&key);
            }
            Ok(())
        })
    }

    /// Annule un retrait : ses forfaits disparaissent, aux mêmes conditions qu'une correction.
    pub fn reinstate(&mut self, seed: Seed) -> Result<Vec<Encounter>> {
        self.attempt(|format, board| {
            ensure(board.journal.is_withdrawn(seed), EngineError::InvalidResult)?;
            for encounter in board.encounters() {
                if encounter.state.is_over() && encounter.involves(seed) && board.journal.is_gone(seed, encounter.key) {
                    format.check_correction(board, encounter)?;
                }
            }
            board.journal.withdrawn.remove(&seed);
            Ok(())
        })
    }

    /// Applique un changement en entier ou pas du tout.
    fn attempt(&mut self, change: impl FnOnce(&dyn Format, &mut Board) -> Result<()>) -> Result<Vec<Encounter>> {
        let mut board = self.board.clone();
        change(self.format.as_ref(), &mut board)?;
        self.format.refresh(&mut board)?;
        let before = std::mem::replace(&mut self.board, board);
        let changed = |encounter: &&Encounter| !before.get(encounter.key).is_some_and(|old| old.looks_like(encounter));
        Ok(self.board.encounters().iter().filter(changed).cloned().collect())
    }

    #[must_use]
    pub fn encounters(&self) -> &[Encounter] {
        self.board.encounters()
    }

    #[must_use]
    pub fn encounter(&self, key: Key) -> Option<&Encounter> {
        self.board.get(key)
    }

    #[must_use]
    pub fn result(&self, key: Key) -> Option<&MatchResult> {
        self.board.journal.results.get(&key)
    }

    #[must_use]
    pub fn is_withdrawn(&self, seed: Seed) -> bool {
        self.board.journal.is_withdrawn(seed)
    }

    /// Dernier tour créé ; 0 avant la génération.
    #[must_use]
    pub fn round(&self) -> u32 {
        self.board.round()
    }

    #[must_use]
    pub fn dependents(&self, key: Key) -> Vec<Key> {
        self.format.dependents(&self.board, key)
    }

    #[must_use]
    pub fn standings(&self) -> Vec<GroupStanding> {
        self.format.standings(&self.board)
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.format.is_complete(&self.board)
    }

    pub fn qualifiers(&self, rule: &Qualification) -> Result<Vec<Seed>> {
        ensure(self.format.accepts(rule), EngineError::InvalidConfig)?;
        ensure(self.is_complete(), EngineError::StageNotComplete)?;
        self.format.qualifiers(&self.board, rule)
    }
}

/// Occupant d'une place, déduit de sa source et des rencontres déjà recalculées.
pub(crate) fn occupant(board: &Board, source: Source) -> Occupant {
    match source {
        Source::Seed(number) if number >= 1 && number as usize <= board.count => {
            Occupant::Entry(Seed::from_index(number as usize - 1))
        }
        Source::Seed(_) | Source::Empty => Occupant::Empty,
        Source::Entry(seed) => Occupant::Entry(seed),
        Source::Winner(key) => board.get(key).map_or(Occupant::Unknown, |encounter| encounter.winner),
        Source::Loser(key) => board.get(key).map_or(Occupant::Unknown, |encounter| encounter.loser),
    }
}
