use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result, ensure};
use crate::seeding::{Qualified, Seed, separate_groups};

/// Règle de passage à l'étape suivante.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Qualification {
    pub per_group: u32,
    pub best_next: u32,
    pub avoid_same_group: bool,
    pub all_advanced: bool,
}

/// Participant classé dans son groupe, avec ce qui le compare à ceux des autres groupes.
#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub seed: Seed,
    pub played: i64,
    /// Comparées dans l'ordre, par match joué.
    pub ratios: [i64; 3],
}

impl Qualification {
    /// Applique la règle à des groupes déjà classés et sans participant retiré.
    pub(crate) fn select(&self, groups: &[(u32, Vec<Candidate>)]) -> Result<Vec<Seed>> {
        ensure(self.best_next as usize <= groups.len(), EngineError::InvalidConfig)?;
        let mut chosen: Vec<Qualified> = (1..=self.per_group).flat_map(|rank| level(groups, rank)).collect();
        chosen.extend(level(groups, self.per_group + 1).into_iter().take(self.best_next as usize));
        if self.avoid_same_group {
            chosen = separate_groups(chosen);
        }
        Ok(chosen.into_iter().map(|qualified| qualified.seed).collect())
    }
}

/// Les participants d'un même rang, du meilleur au moins bon.
fn level(groups: &[(u32, Vec<Candidate>)], rank: u32) -> Vec<Qualified> {
    let mut rows: Vec<(u32, &Candidate)> =
        groups.iter().filter_map(|(group, rows)| Some((*group, rows.get(rank as usize - 1)?))).collect();
    rows.sort_by(|(group_a, a), (group_b, b)| {
        // Moyennes comparées par produit en croix, sans nombre à virgule.
        let ratios = |a: &Candidate, b: &Candidate| a.ratios.map(|value| value * b.played.max(1));
        ratios(b, a).cmp(&ratios(a, b)).then(group_a.cmp(group_b))
    });
    rows.into_iter().map(|(group, candidate)| Qualified { group, rank, seed: candidate.seed }).collect()
}
