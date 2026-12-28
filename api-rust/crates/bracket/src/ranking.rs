use crate::text_enum;

text_enum!(
    /// Critère de départage (`formats/README.md`, § 4) ; le seed est toujours ajouté à la fin.
    Criterion {
        Points => "points",
        HeadToHead => "head_to_head",
        GameDiff => "game_diff",
        ScoreDiff => "score_diff",
        ScoreFor => "score_for",
        Wins => "wins",
        Losses => "losses",
        Buchholz => "buchholz",
        Countback => "countback",
        LastGame => "last_game",
    }
);

/// Ordonne un bloc critère par critère, du meilleur au moins bon. L'ordre reçu départage le reste.
///
/// `value` rend une valeur où plus grand signifie meilleur. `head_to_head` rend `None` quand le
/// critère est à ignorer pour ce bloc.
pub(crate) fn order<T: Copy, V: Ord>(
    entries: Vec<T>,
    criteria: &[Criterion],
    value: &impl Fn(T, Criterion) -> V,
    head_to_head: &impl Fn(&[T]) -> Option<Vec<V>>,
) -> Vec<T> {
    let Some((&criterion, rest)) = criteria.split_first().filter(|_| entries.len() > 1) else {
        return entries;
    };
    let values = if criterion == Criterion::HeadToHead {
        let Some(values) = head_to_head(&entries) else {
            return order(entries, rest, value, head_to_head);
        };
        values
    } else {
        entries.iter().map(|&entry| value(entry, criterion)).collect()
    };
    let mut valued: Vec<(V, T)> = values.into_iter().zip(entries).collect();
    valued.sort_by(|a, b| b.0.cmp(&a.0));
    let blocks: Vec<Vec<T>> =
        valued.chunk_by(|a, b| a.0 == b.0).map(|block| block.iter().map(|&(_, entry)| entry).collect()).collect();
    // La confrontation directe se recalcule dans chaque sous-bloc tant qu'elle sépare.
    let following = if criterion == Criterion::HeadToHead && blocks.len() > 1 { criteria } else { rest };
    blocks.into_iter().flat_map(|block| order(block, following, value, head_to_head)).collect()
}
