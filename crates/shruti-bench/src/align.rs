//! Aligning what was heard with what was said, word by word: the fewest substitutions,
//! deletions and insertions that turn the reference into the hearing (Levenshtein distance over
//! words), with the steps that make it up.

/// Words in one transcript the aligner takes. The table it fills has one cell per pair of
/// words, so a longer transcript is refused when the manifest is checked.
pub const WORDS_MAX: usize = 2_000;

/// One step of an alignment. Positions count words from 0 in the reference and the hearing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Edit {
    /// The word was heard as said.
    Same {
        /// Its position in the reference.
        reference: usize,
        /// Its position in the hearing.
        heard: usize,
    },
    /// Another word was heard in its place.
    Substituted {
        /// The position of the word said.
        reference: usize,
        /// The position of the word heard instead.
        heard: usize,
    },
    /// The word said was not heard.
    Deleted {
        /// Its position in the reference.
        reference: usize,
    },
    /// A word was heard that was not said.
    Inserted {
        /// Its position in the hearing.
        heard: usize,
    },
}

/// Aligns two word lists, already in the form they are compared in.
///
/// Among alignments of the fewest edits it prefers, walking back from the end, a match, then a
/// deletion, then an insertion, then a substitution: so a dropped word is counted as dropped
/// ("valve not open" heard as "valve open now" drops "not" and adds "now", rather than turning
/// "not" into "open"). Only the first [`WORDS_MAX`] words of each list are aligned; words past
/// that are counted as said and not heard, or heard and not said.
///
/// ```
/// use shruti_bench::align::{Edit, align};
/// let said = ["take", "the", "left", "one"].map(String::from);
/// let heard = ["take", "left", "one", "now"].map(String::from);
/// let edits = align(&said, &heard);
/// assert!(edits.contains(&Edit::Deleted { reference: 1 }));
/// assert!(edits.contains(&Edit::Inserted { heard: 3 }));
/// ```
#[must_use]
pub fn align(reference: &[String], heard: &[String]) -> Vec<Edit> {
    let (all_said, all_heard) = (reference.len(), heard.len());
    let reference = reference.get(..WORDS_MAX).unwrap_or(reference);
    let heard = heard.get(..WORDS_MAX).unwrap_or(heard);
    let table = Table::fill(reference, heard);
    let mut edits = table.walk_back(reference, heard);
    edits.extend((reference.len()..all_said).map(|reference| Edit::Deleted { reference }));
    edits.extend((heard.len()..all_heard).map(|heard| Edit::Inserted { heard }));
    edits
}

/// The words said and the words heard.
type Words<'a> = (&'a [String], &'a [String]);

/// The edit distances of every pair of beginnings: cell (row, column) holds the distance
/// between the first `row` words said and the first `column` words heard.
struct Table {
    /// Cells in a row: words heard, plus one.
    width: usize,
    /// The cells, row after row.
    costs: Vec<u32>,
}

impl Table {
    /// Fills the table for two word lists.
    fn fill(reference: &[String], heard: &[String]) -> Table {
        let width = heard.len().saturating_add(1);
        let rows = reference.len().saturating_add(1);
        let mut table = Table {
            width,
            costs: vec![0; width.saturating_mul(rows)],
        };
        for row in 0..rows {
            table.fill_row(row, reference, heard);
        }
        table
    }

    /// Fills one row from the row above it.
    fn fill_row(&mut self, row: usize, reference: &[String], heard: &[String]) {
        for column in 0..self.width {
            let cost = match (row.checked_sub(1), column.checked_sub(1)) {
                (None, _) => count(column),
                (_, None) => count(row),
                (Some(above), Some(left)) => {
                    let differs = u32::from(reference.get(above) != heard.get(left));
                    let substitute = self.cost(above, left).saturating_add(differs);
                    let delete = self.cost(above, column).saturating_add(1);
                    let insert = self.cost(row, left).saturating_add(1);
                    substitute.min(delete).min(insert)
                }
            };
            self.set(row, column, cost);
        }
    }

    /// The edits of a cheapest alignment, in order.
    fn walk_back(&self, reference: &[String], heard: &[String]) -> Vec<Edit> {
        let (mut row, mut column) = (reference.len(), heard.len());
        let mut edits = Vec::with_capacity(row.max(column));
        let words = (reference, heard);
        while let Some(edit) = self.step_back(row, column, words) {
            edits.push(edit);
            match edit {
                Edit::Same { reference, heard } | Edit::Substituted { reference, heard } => {
                    (row, column) = (reference, heard);
                }
                Edit::Deleted { reference } => row = reference,
                Edit::Inserted { heard } => column = heard,
            }
        }
        edits.reverse();
        edits
    }

    /// The last edit of a cheapest alignment of the first `row` and `column` words; none at
    /// the start.
    fn step_back(&self, row: usize, column: usize, words: Words<'_>) -> Option<Edit> {
        let (said, heard) = words;
        let here = self.cost(row, column);
        let above = row.checked_sub(1);
        let left = column.checked_sub(1);
        let diagonal = above.zip(left).map(|(above, left)| {
            let same = said.get(above) == heard.get(left);
            let cost = self.cost(above, left).saturating_add(u32::from(!same));
            (above, left, same, cost == here)
        });
        if let Some((reference, heard, true, true)) = diagonal {
            return Some(Edit::Same { reference, heard });
        }
        if let Some(above) = above
            && (left.is_none() || self.cost(above, column).saturating_add(1) == here)
        {
            return Some(Edit::Deleted { reference: above });
        }
        if let Some(left) = left
            && (above.is_none() || self.cost(row, left).saturating_add(1) == here)
        {
            return Some(Edit::Inserted { heard: left });
        }
        diagonal.map(|(reference, heard, _, _)| Edit::Substituted { reference, heard })
    }

    /// The cost in a cell; the largest cost outside the table.
    fn cost(&self, row: usize, column: usize) -> u32 {
        self.index(row, column)
            .and_then(|index| self.costs.get(index).copied())
            .unwrap_or(u32::MAX)
    }

    /// Sets a cell inside the table.
    fn set(&mut self, row: usize, column: usize, cost: u32) {
        if let Some(cell) = self
            .index(row, column)
            .and_then(|index| self.costs.get_mut(index))
        {
            *cell = cost;
        }
    }

    /// Where a cell is in the list of cells.
    fn index(&self, row: usize, column: usize) -> Option<usize> {
        row.checked_mul(self.width)?.checked_add(column)
    }
}

/// A count of words as a cost; the table is never wider than [`WORDS_MAX`].
fn count(words: usize) -> u32 {
    u32::try_from(words).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    fn tally(edits: &[Edit]) -> (usize, usize, usize, usize) {
        let mut counts = (0, 0, 0, 0);
        for edit in edits {
            match edit {
                Edit::Same { .. } => counts.0 += 1,
                Edit::Substituted { .. } => counts.1 += 1,
                Edit::Deleted { .. } => counts.2 += 1,
                Edit::Inserted { .. } => counts.3 += 1,
            }
        }
        counts
    }

    // covers: REQ-BENCH-002
    #[test]
    fn identical_lists_align_word_for_word() {
        let said = words("the box is on the left");
        let edits = align(&said, &said);
        assert_eq!(tally(&edits), (6, 0, 0, 0));
        assert_eq!(
            edits[2],
            Edit::Same {
                reference: 2,
                heard: 2
            }
        );
    }

    // covers: REQ-BENCH-002
    #[test]
    fn one_substitution_is_found_at_its_place() {
        let edits = align(&words("open the left door"), &words("open the right door"));
        assert_eq!(tally(&edits), (3, 1, 0, 0));
        assert_eq!(
            edits[2],
            Edit::Substituted {
                reference: 2,
                heard: 2
            }
        );
    }

    // covers: REQ-BENCH-002
    #[test]
    fn a_dropped_word_is_a_deletion() {
        let edits = align(
            &words("the door is not locked"),
            &words("the door is locked"),
        );
        assert_eq!(tally(&edits), (4, 0, 1, 0));
        assert!(edits.contains(&Edit::Deleted { reference: 3 }));
    }

    // covers: REQ-BENCH-002
    #[test]
    fn an_extra_word_is_an_insertion() {
        let edits = align(&words("close the lid"), &words("close the the lid"));
        assert_eq!(tally(&edits), (3, 0, 0, 1));
    }

    // covers: REQ-BENCH-002
    #[test]
    fn empty_sides_are_all_deletions_or_all_insertions() {
        assert_eq!(tally(&align(&words("one two three"), &[])), (0, 0, 3, 0));
        assert_eq!(tally(&align(&[], &words("one two"))), (0, 0, 0, 2));
        assert!(align(&[], &[]).is_empty());
    }

    // covers: REQ-BENCH-002
    #[test]
    fn mixed_edits_add_up_to_the_distance() {
        // said: a b c d e f; heard: a x c e f g -> b->x substituted, d deleted, g inserted:
        // 3 edits, where substitutions alone would take 4.
        let edits = align(&words("a b c d e f"), &words("a x c e f g"));
        assert_eq!(tally(&edits), (4, 1, 1, 1));
        assert!(edits.contains(&Edit::Substituted {
            reference: 1,
            heard: 1
        }));
        assert!(edits.contains(&Edit::Deleted { reference: 3 }));
        assert!(edits.contains(&Edit::Inserted { heard: 5 }));
    }

    // covers: REQ-BENCH-002
    #[test]
    fn every_word_of_both_sides_appears_once_in_order() {
        let said = words("pick up the second box from the shelf");
        let heard = words("pick the second fox from shelf please");
        let edits = align(&said, &heard);
        let (mut next_said, mut next_heard) = (0, 0);
        for edit in &edits {
            match *edit {
                Edit::Same { reference, heard } | Edit::Substituted { reference, heard } => {
                    assert_eq!((reference, heard), (next_said, next_heard));
                    next_said += 1;
                    next_heard += 1;
                }
                Edit::Deleted { reference } => {
                    assert_eq!(reference, next_said);
                    next_said += 1;
                }
                Edit::Inserted { heard } => {
                    assert_eq!(heard, next_heard);
                    next_heard += 1;
                }
            }
        }
        assert_eq!((next_said, next_heard), (said.len(), heard.len()));
    }

    // covers: REQ-BENCH-002
    #[test]
    fn a_dropped_word_stays_dropped_when_a_substitution_costs_the_same() {
        // Both "not -> open, open -> now" and "not dropped, now added" take two edits: the
        // dropped "not" must be counted as dropped.
        let edits = align(&words("valve not open"), &words("valve open now"));
        assert!(edits.contains(&Edit::Deleted { reference: 1 }));
        assert!(edits.contains(&Edit::Inserted { heard: 2 }));
        assert_eq!(tally(&edits), (2, 0, 1, 1));
    }

    // covers: REQ-BENCH-002
    #[test]
    fn words_heard_past_the_limit_are_counted_as_added() {
        let heard: Vec<String> = (0..WORDS_MAX + 500).map(|_| "again".to_owned()).collect();
        let edits = align(&words("say it once"), &heard);
        // Three words said, none heard right: three substituted, every other word heard added,
        // the 500 past the limit included.
        assert_eq!(tally(&edits), (0, 3, 0, WORDS_MAX + 500 - 3));
    }
}
