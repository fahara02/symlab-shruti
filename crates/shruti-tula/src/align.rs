//! Levenshtein over any units, with the crate's tie-breaking (diagonal, then deletion, then
//! insertion), its counts carried forward along the choices made.

/// The errors on the cheapest path to a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Units replaced.
    pub substitutions: u32,
    /// Reference units missing from the hypothesis.
    pub deletions: u32,
    /// Hypothesis units not in the reference.
    pub insertions: u32,
}

impl Counts {
    /// The cost: every error counts 1.
    fn cost(self) -> u32 {
        self.substitutions
            .saturating_add(self.deletions)
            .saturating_add(self.insertions)
    }

    /// One more deletion.
    fn deleted(self) -> Counts {
        Counts {
            deletions: self.deletions.saturating_add(1),
            ..self
        }
    }

    /// One more insertion.
    fn inserted(self) -> Counts {
        Counts {
            insertions: self.insertions.saturating_add(1),
            ..self
        }
    }
}

/// The predecessor a cell chose.
pub(crate) const DIAGONAL: u8 = 0;
/// A deletion: from the cell above (one reference unit fewer).
pub(crate) const DELETION: u8 = 1;
/// An insertion: from the cell to the left (one hypothesis unit fewer).
pub(crate) const INSERTION: u8 = 2;

/// The three ways into a cell.
struct Ways {
    /// The diagonal cell and whether the two units are the same.
    diagonal: (Counts, bool),
    /// The cell one reference unit back.
    deletion: Counts,
    /// The cell one hypothesis unit back.
    insertion: Counts,
}

/// The cheapest way in, preferring the diagonal, then a deletion, then an insertion.
fn pick(ways: &Ways) -> (Counts, u8) {
    let (diagonal, same) = ways.diagonal;
    let diagonal = if same {
        diagonal
    } else {
        Counts {
            substitutions: diagonal.substitutions.saturating_add(1),
            ..diagonal
        }
    };
    let deletion = ways.deletion.deleted();
    let insertion = ways.insertion.inserted();
    if diagonal.cost() <= deletion.cost() && diagonal.cost() <= insertion.cost() {
        (diagonal, DIAGONAL)
    } else if deletion.cost() <= insertion.cost() {
        (deletion, DELETION)
    } else {
        (insertion, INSERTION)
    }
}

/// A sweep of the table one line at a time, keeping one line: rows (outer = reference) or,
/// transposed, columns (outer = hypothesis), so the line is as long as the shorter text.
struct Sweep {
    /// Outer is the hypothesis.
    transposed: bool,
    /// Every cell's choice, row by row, when the alignment is wanted (never transposed).
    choices: Option<Vec<u8>>,
}

impl Sweep {
    /// Notes a cell's choice.
    fn note(&mut self, choice: u8) {
        if let Some(choices) = self.choices.as_mut() {
            choices.push(choice);
        }
    }

    /// One step along the outer axis, and the choice it is.
    fn outer_step(&self, counts: Counts) -> (Counts, u8) {
        if self.transposed {
            (counts.inserted(), INSERTION)
        } else {
            (counts.deleted(), DELETION)
        }
    }

    /// One step along the inner axis, and the choice it is.
    fn inner_step(&self, counts: Counts) -> (Counts, u8) {
        if self.transposed {
            (counts.deleted(), DELETION)
        } else {
            (counts.inserted(), INSERTION)
        }
    }

    /// The whole table; the counts of its last cell.
    fn run<T: PartialEq>(&mut self, outer: &[T], inner: &[T]) -> Counts {
        let mut line = Vec::with_capacity(inner.len().saturating_add(1));
        let mut cell = Counts::default();
        line.push(cell);
        self.note(DIAGONAL);
        for _ in inner {
            let (next, choice) = self.inner_step(cell);
            cell = next;
            line.push(cell);
            self.note(choice);
        }
        for unit in outer {
            self.line(&mut line, unit, inner);
        }
        line.last().copied().unwrap_or_default()
    }

    /// The next line of the table, in place, for one outer unit.
    fn line<T: PartialEq>(&mut self, line: &mut [Counts], unit: &T, inner: &[T]) {
        let Some((first, rest)) = line.split_first_mut() else {
            return;
        };
        let mut diagonal = *first;
        let (mut before, choice) = self.outer_step(*first);
        *first = before;
        self.note(choice);
        for (slot, other) in rest.iter_mut().zip(inner) {
            let (from_outer, from_inner) = (*slot, before);
            let (deletion, insertion) = if self.transposed {
                (from_inner, from_outer)
            } else {
                (from_outer, from_inner)
            };
            let ways = Ways {
                diagonal: (diagonal, unit == other),
                deletion,
                insertion,
            };
            let (cell, choice) = pick(&ways);
            diagonal = from_outer;
            *slot = cell;
            before = cell;
            self.note(choice);
        }
    }
}

/// The counts alone, in memory proportional to the shorter text.
pub(crate) fn counts<T: PartialEq>(reference: &[T], hypothesis: &[T]) -> Counts {
    let transposed = hypothesis.len() > reference.len();
    let mut sweep = Sweep {
        transposed,
        choices: None,
    };
    if transposed {
        sweep.run(hypothesis, reference)
    } else {
        sweep.run(reference, hypothesis)
    }
}

/// The counts and the choices along the alignment, first to last: each a pair of the choice
/// and the reference and hypothesis positions it ends at (one past the units it uses).
pub(crate) fn align<T: PartialEq>(
    reference: &[T],
    hypothesis: &[T],
) -> (Counts, Vec<(u8, usize, usize)>) {
    let width = hypothesis.len().saturating_add(1);
    let cells = reference.len().saturating_add(1).saturating_mul(width);
    let mut sweep = Sweep {
        transposed: false,
        choices: Some(Vec::with_capacity(cells)),
    };
    let counts = sweep.run(reference, hypothesis);
    let choices = sweep.choices.unwrap_or_default();
    let mut path = Vec::new();
    let (mut row, mut column) = (reference.len(), hypothesis.len());
    while row > 0 || column > 0 {
        let at = row.saturating_mul(width).saturating_add(column);
        let Some(&choice) = choices.get(at) else {
            break;
        };
        path.push((choice, row, column));
        if choice != INSERTION {
            row = row.saturating_sub(1);
        }
        if choice != DELETION {
            column = column.saturating_sub(1);
        }
    }
    path.reverse();
    (counts, path)
}
