pub fn place<K: Clone + PartialEq>(
    displayed: &[K],
    incoming: &[K],
    selected: Option<&K>,
    navigated: bool,
) -> Vec<K> {
    if !navigated || selected.is_none() {
        return incoming.to_vec();
    }
    let kept = displayed.iter().filter(|key| incoming.contains(key));
    let arrived = incoming.iter().filter(|key| !displayed.contains(key));
    kept.chain(arrived).cloned().collect()
}

pub fn neighbor<K: Clone + PartialEq>(before: &[K], after: &[K], removed: &K) -> Option<K> {
    let Some(at) = before.iter().position(|key| key == removed) else {
        return after.first().cloned();
    };
    (1..before.len())
        .flat_map(|distance| [at.checked_add(distance), at.checked_sub(distance)])
        .flatten()
        .filter_map(|index| before.get(index))
        .find(|key| after.contains(key))
        .or_else(|| after.first())
        .cloned()
}

#[cfg(test)]
#[path = "../../tests/unit/host/order.rs"]
pub(crate) mod tests;
