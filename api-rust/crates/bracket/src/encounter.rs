use std::fmt;
use std::str::FromStr;

use crate::seeding::Seed;
use crate::text_enum;

text_enum!(
    /// Sorte de groupe, dans l'ordre où le contrat liste les rencontres.
    GroupKind {
        Pool => "pool",
        Winners => "winners",
        Losers => "losers",
        Final => "final",
        ThirdPlace => "third_place",
        Swiss => "swiss",
        Ffa => "ffa",
        Ladder => "ladder",
    }
);

text_enum!(Outcome {
    Played => "played",
    Forfeit => "forfeit",
    DoubleForfeit => "double_forfeit",
    Bye => "bye",
});

/// Clé stable d'une rencontre dans son étape (`formats/README.md`, § 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub kind: GroupKind,
    /// Numéro de poule ; 1 ailleurs.
    pub group: u32,
    pub round: u32,
    pub position: u32,
}

impl Key {
    #[must_use]
    pub const fn new(kind: GroupKind, round: u32, position: u32) -> Self {
        Self { kind, group: 1, round, position }
    }

    #[must_use]
    pub const fn pool(group: u32, round: u32, position: u32) -> Self {
        Self { kind: GroupKind::Pool, group, round, position }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = match self.kind {
            GroupKind::Pool => return write!(f, "G{}-R{}-M{}", self.group, self.round, self.position),
            GroupKind::Ladder => return write!(f, "D-M{}", self.position),
            GroupKind::Winners => 'W',
            GroupKind::Losers => 'L',
            GroupKind::Final => 'F',
            GroupKind::ThirdPlace => 'P',
            GroupKind::Swiss => 'S',
            GroupKind::Ffa => 'H',
        };
        write!(f, "{prefix}-R{}-M{}", self.round, self.position)
    }
}

/// Texte qui n'est pas une clé de rencontre.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("clé de rencontre inconnue : {0}")]
pub struct InvalidKey(String);

impl FromStr for Key {
    type Err = InvalidKey;

    fn from_str(text: &str) -> Result<Self, InvalidKey> {
        let number = |part: Option<&str>, prefix: char| part?.strip_prefix(prefix)?.parse::<u32>().ok().filter(|n| *n > 0);
        let parse = || {
            let mut parts = text.split('-');
            let head = parts.next()?;
            let key = match head {
                "D" => Self::new(GroupKind::Ladder, 1, number(parts.next(), 'M')?),
                "W" | "L" | "F" | "P" | "S" | "H" => {
                    let kind = match head {
                        "W" => GroupKind::Winners,
                        "L" => GroupKind::Losers,
                        "F" => GroupKind::Final,
                        "P" => GroupKind::ThirdPlace,
                        "S" => GroupKind::Swiss,
                        _ => GroupKind::Ffa,
                    };
                    Self::new(kind, number(parts.next(), 'R')?, number(parts.next(), 'M')?)
                }
                _ => Self::pool(number(Some(head), 'G')?, number(parts.next(), 'R')?, number(parts.next(), 'M')?),
            };
            parts.next().is_none().then_some(key)
        };
        parse().ok_or_else(|| InvalidKey(text.to_owned()))
    }
}

/// Origine explicite d'une place (`domain.md`, § 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Numéro de seed ; au-delà de l'effectif, la place est vide.
    Seed(u32),
    Winner(Key),
    Loser(Key),
    Entry(Seed),
    Empty,
}

impl Source {
    /// Rencontre qui alimente cette place.
    #[must_use]
    pub const fn feeder(self) -> Option<Key> {
        match self {
            Self::Winner(key) | Self::Loser(key) => Some(key),
            Self::Seed(_) | Self::Entry(_) | Self::Empty => None,
        }
    }
}

/// Ce qui occupe une place ou sort d'une rencontre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Occupant {
    #[default]
    Unknown,
    /// Définitivement vide.
    Empty,
    Entry(Seed),
}

impl Occupant {
    #[must_use]
    pub const fn entry(self) -> Option<Seed> {
        match self {
            Self::Entry(seed) => Some(seed),
            Self::Unknown | Self::Empty => None,
        }
    }

    #[must_use]
    pub fn is(self, seed: Seed) -> bool {
        self == Self::Entry(seed)
    }
}

/// État d'une rencontre pour le moteur : une rencontre terminée a toujours une issue.
///
/// `live`, `reported` et `disputed` n'existent que dans la base : ici, la rencontre est prête.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Pending,
    Ready,
    Completed(Outcome),
    Cancelled,
}

impl State {
    #[must_use]
    pub const fn is_over(self) -> bool {
        matches!(self, Self::Completed(_) | Self::Cancelled)
    }

    #[must_use]
    pub const fn is_completed(self) -> bool {
        matches!(self, Self::Completed(_))
    }

    #[must_use]
    pub const fn outcome(self) -> Option<Outcome> {
        match self {
            Self::Completed(outcome) => Some(outcome),
            Self::Pending | Self::Ready | Self::Cancelled => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::Completed(_) => "completed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub source: Source,
    pub occupant: Occupant,
    pub score: Option<i64>,
    /// Place dans un heat.
    pub rank: Option<u32>,
}

impl Slot {
    #[must_use]
    pub const fn new(source: Source) -> Self {
        let occupant = match source {
            Source::Entry(seed) => Occupant::Entry(seed),
            Source::Empty => Occupant::Empty,
            Source::Seed(_) | Source::Winner(_) | Source::Loser(_) => Occupant::Unknown,
        };
        Self { source, occupant, score: None, rank: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encounter {
    pub key: Key,
    pub best_of: u32,
    pub state: State,
    /// `Unknown` : pas encore de vainqueur, ou nul. `Empty` : personne n'avance.
    pub winner: Occupant,
    pub loser: Occupant,
    pub slots: Vec<Slot>,
    pub(crate) game_diff: [i64; 2],
    pub(crate) totals: [i64; 2],
}

impl Encounter {
    #[must_use]
    pub fn new(key: Key, best_of: u32, sources: impl IntoIterator<Item = Source>) -> Self {
        Self {
            key,
            best_of,
            state: State::Pending,
            winner: Occupant::Unknown,
            loser: Occupant::Unknown,
            slots: sources.into_iter().map(Slot::new).collect(),
            game_diff: [0; 2],
            totals: [0; 2],
        }
    }

    pub(crate) fn reset(&mut self, state: State) {
        self.state = state;
        self.winner = Occupant::Unknown;
        self.loser = Occupant::Unknown;
        self.game_diff = [0; 2];
        self.totals = [0; 2];
        for slot in &mut self.slots {
            slot.score = None;
            slot.rank = None;
        }
    }

    /// Participants connus, dans l'ordre des places.
    pub fn present(&self) -> impl Iterator<Item = Seed> + '_ {
        self.slots.iter().filter_map(|slot| slot.occupant.entry())
    }

    #[must_use]
    pub fn involves(&self, seed: Seed) -> bool {
        self.slots.iter().any(|slot| slot.occupant.is(seed))
    }

    /// Occupants des deux places d'un duel.
    pub(crate) fn sides(&self) -> [Occupant; 2] {
        [0, 1].map(|i| self.slots.get(i).map_or(Occupant::Empty, |slot| slot.occupant))
    }

    /// Même rencontre du point de vue de l'appelant : les cumuls internes ne comptent pas.
    pub(crate) fn looks_like(&self, other: &Self) -> bool {
        self.state == other.state
            && self.winner == other.winner
            && self
                .slots
                .iter()
                .map(|slot| (slot.occupant, slot.score))
                .eq(other.slots.iter().map(|slot| (slot.occupant, slot.score)))
    }
}
