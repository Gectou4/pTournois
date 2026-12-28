//! Seeds, serpentin et séparation des groupes (`formats/README.md`, § 3 et 6).

/// Rang d'un participant dans son étape, à partir de 1. C'est son identité pour le moteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Seed(u32);

impl Seed {
    /// Seed du participant rangé à cette position (à partir de 0).
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        // Un effectif tient toujours dans un u32.
        #[allow(clippy::cast_possible_truncation)]
        Self(index as u32 + 1)
    }

    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize - 1
    }

    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }

    pub fn all(count: usize) -> impl DoubleEndedIterator<Item = Self> + Clone {
        (0..count).map(Self::from_index)
    }
}

/// Participant qualifié, avec le groupe et le rang d'où il vient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Qualified {
    pub group: u32,
    pub rank: u32,
    pub seed: Seed,
}

/// Ordre des numéros de seed au premier tour d'un arbre de `size` places.
#[must_use]
pub fn bracket_order(size: usize) -> Vec<usize> {
    let mut order = vec![1];
    while order.len() < size {
        let total = order.len() * 2 + 1;
        order = order.into_iter().flat_map(|seed| [seed, total - seed]).collect();
    }
    order
}

/// Distribue les éléments par rangées, de gauche à droite puis de droite à gauche.
pub fn serpentine<T>(items: impl IntoIterator<Item = T>, groups: usize) -> Vec<Vec<T>> {
    let mut result: Vec<Vec<T>> = (0..groups).map(|_| Vec::new()).collect();
    for (i, item) in items.into_iter().enumerate().take_while(|_| groups > 0) {
        let column = i % groups;
        result[if (i / groups).is_multiple_of(2) { column } else { groups - 1 - column }].push(item);
    }
    result
}

/// Évite qu'un match de poule se rejoue au premier tour de l'arbre suivant.
#[must_use]
pub fn separate_groups(mut seeds: Vec<Qualified>) -> Vec<Qualified> {
    let count = seeds.len();
    let size = count.next_power_of_two();
    if count < 2 {
        return seeds;
    }
    let order = bracket_order(size);
    let mut opponent = vec![0; size + 1];
    for &[top, low] in order.as_chunks::<2>().0 {
        opponent[top] = low;
        opponent[low] = top;
    }
    let conflict = |seeds: &[Qualified], seed: usize| match (seeds.get(seed - 1), seeds.get(opponent[seed] - 1)) {
        (Some(a), Some(b)) => a.group == b.group,
        _ => false,
    };
    for (top, &low) in opponent.iter().enumerate().take(size / 2 + 1).skip(1) {
        if !conflict(&seeds, top) {
            continue;
        }
        let mut others: Vec<usize> =
            (1..=count).filter(|&other| other != low && seeds[other - 1].rank == seeds[low - 1].rank).collect();
        others.sort_by_key(|&other| (other.abs_diff(low), std::cmp::Reverse(other)));
        for other in others {
            seeds.swap(low - 1, other - 1);
            if !conflict(&seeds, low) && !conflict(&seeds, other) {
                break;
            }
            seeds.swap(low - 1, other - 1);
        }
    }
    seeds
}
