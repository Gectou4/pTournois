use bracket::text_enum;

use crate::{ConflictCode, MapId, Refusal};

text_enum!(
    /// Tour de `ruleset.veto` : une action et le camp qui la joue.
    VetoTurn {
        BanA => "ban_a",
        BanB => "ban_b",
        PickA => "pick_a",
        PickB => "pick_b",
        Decider => "decider",
    }
);

text_enum!(VetoAction {
    Ban => "ban",
    Pick => "pick",
    Decider => "decider",
});

/// Action jouée, à ajouter à celles de la rencontre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VetoStep {
    /// Place qui a choisi ; `None` pour la carte décisive.
    pub slot: Option<u32>,
    pub action: VetoAction,
    pub map: MapId,
}

impl VetoTurn {
    const fn parts(self) -> (VetoAction, Option<u32>) {
        match self {
            Self::BanA => (VetoAction::Ban, Some(1)),
            Self::BanB => (VetoAction::Ban, Some(2)),
            Self::PickA => (VetoAction::Pick, Some(1)),
            Self::PickB => (VetoAction::Pick, Some(2)),
            Self::Decider => (VetoAction::Decider, None),
        }
    }
}

/// Joue le tour suivant. La carte décisive qui suit est la première restante : elle s'ajoute d'elle-même.
pub fn veto(turns: &[VetoTurn], pool: &[MapId], used: &[MapId], slot: u32, map: MapId) -> Result<Vec<VetoStep>, Refusal> {
    let (action, turn) = match turns.get(used.len()).map(|turn| turn.parts()) {
        Some((action, Some(turn))) => (action, turn),
        _ => return Err(ConflictCode::InvalidTransition.because("Le choix des cartes est terminé.")),
    };
    if slot != turn {
        return Err(ConflictCode::NotYourTurn.into());
    }
    if !pool.contains(&map) || used.contains(&map) {
        return Err(Refusal::field("/map_id", "Carte absente de la sélection ou déjà utilisée."));
    }
    let mut steps = vec![VetoStep { slot: Some(slot), action, map }];
    let left = pool.iter().copied().find(|other| *other != map && !used.contains(other));
    if let (Some(VetoTurn::Decider), Some(map)) = (turns.get(used.len() + 1), left) {
        steps.push(VetoStep { slot: None, action: VetoAction::Decider, map });
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::{VetoAction, VetoTurn, veto};
    use crate::{ConflictCode, MapId, Refusal};

    const TURNS: &[VetoTurn] = &[VetoTurn::BanA, VetoTurn::PickB, VetoTurn::Decider];

    fn pool() -> Vec<MapId> {
        (1..=3).map(|n| MapId(Uuid::from_u128(n))).collect()
    }

    #[test]
    fn the_last_map_is_the_decider() {
        let maps = pool();
        assert_eq!(veto(TURNS, &maps, &[], 1, maps[1]).unwrap().len(), 1);
        let steps = veto(TURNS, &maps, &maps[1..2], 2, maps[0]).unwrap();
        assert_eq!((steps[0].action, steps[1].action, steps[1].map), (VetoAction::Pick, VetoAction::Decider, maps[2]));
    }

    #[test]
    fn turns_and_maps_are_checked() {
        let maps = pool();
        assert_eq!(veto(TURNS, &maps, &[], 2, maps[0]), Err(ConflictCode::NotYourTurn.into()));
        assert!(matches!(veto(TURNS, &maps, &maps[..1], 2, maps[0]), Err(Refusal::Field { .. })));
        assert!(matches!(veto(TURNS, &maps, &maps, 1, maps[0]), Err(Refusal::Conflict { .. })));
    }
}
