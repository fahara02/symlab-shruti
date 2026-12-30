//! The optimal string alignment distance, banded to a limit.

/// The rows of the table kept while filling it, each `n + 1` cells capped at `limit + 1`.
struct Rows {
    /// Row `i - 2`.
    before: Vec<usize>,
    /// Row `i - 1`.
    last: Vec<usize>,
    /// Row `i`.
    row: Vec<usize>,
}

/// The distance of `left` and `right` (substitutions, insertions, deletions and adjacent
/// transpositions, each 1, no substring edited twice) when it is at most `limit`. Only the
/// cells within `limit` of the diagonal are filled, and the table is given up as soon as a row
/// has no cell within the limit; `cells` counts the cells filled.
pub(crate) fn within<T: PartialEq>(
    left: &[T],
    right: &[T],
    limit: usize,
    cells: &mut u64,
) -> Option<usize> {
    if left.len().abs_diff(right.len()) > limit {
        return None;
    }
    let cap = limit.saturating_add(1);
    let width = right.len().saturating_add(1);
    let mut rows = Rows {
        before: vec![cap; width],
        last: (0..width).map(|column| column.min(cap)).collect(),
        row: vec![cap; width],
    };
    for i in 1..=left.len() {
        rows.row.fill(cap);
        if let Some(first) = rows.row.first_mut() {
            *first = i.min(cap);
        }
        let low = i.saturating_sub(limit).max(1);
        let high = i.saturating_add(limit).min(right.len());
        for j in low..=high {
            let value = cell(&rows, (left, right), (i, j)).min(cap);
            if let Some(slot) = rows.row.get_mut(j) {
                *slot = value;
            }
            *cells = cells.saturating_add(1);
        }
        if rows.row.iter().all(|value| *value > limit) {
            return None;
        }
        std::mem::swap(&mut rows.before, &mut rows.last);
        std::mem::swap(&mut rows.last, &mut rows.row);
    }
    rows.last
        .last()
        .copied()
        .filter(|distance| *distance <= limit)
}

/// The value of cell `(i, j)` (both from 1) from the cells before it.
fn cell<T: PartialEq>(rows: &Rows, (left, right): (&[T], &[T]), (i, j): (usize, usize)) -> usize {
    let at = |row: &[usize], column: usize| row.get(column).copied().unwrap_or(usize::MAX);
    let (i1, j1) = (i.saturating_sub(1), j.saturating_sub(1));
    let same = left.get(i1) == right.get(j1);
    let substitute = at(&rows.last, j1).saturating_add(usize::from(!same));
    let delete = at(&rows.last, j).saturating_add(1);
    let insert = at(&rows.row, j1).saturating_add(1);
    let mut best = substitute.min(delete).min(insert);
    if i > 1 && j > 1 {
        let (i2, j2) = (i.saturating_sub(2), j.saturating_sub(2));
        let swapped = left.get(i1) == right.get(j2) && left.get(i2) == right.get(j1);
        if swapped && !same {
            best = best.min(at(&rows.before, j2).saturating_add(1));
        }
    }
    best
}
