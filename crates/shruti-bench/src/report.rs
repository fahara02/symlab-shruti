//! The report: one hearing per recogniser and clip, a row per recogniser and language, and an
//! order per language, as a plain table and as JSON. It holds counts, times and names only:
//! no sound, and no text said or heard.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Serialize, Serializer};
use shruti_hear::HearFailure;

use crate::score::Counts;

/// How one hearing ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// The recogniser answered with text.
    Heard,
    /// It did not; why.
    Failed(HearFailure),
}

impl Outcome {
    /// Its name in the report: `heard`, or the failure's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Outcome::Heard => "heard",
            Outcome::Failed(failure) => failure.name(),
        }
    }
}

impl Serialize for Outcome {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// One recogniser hearing one clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hearing {
    /// The recogniser's name.
    pub recogniser: String,
    /// The clip's name.
    pub clip: String,
    /// The clip's language.
    pub language: String,
    /// How it ended.
    pub outcome: Outcome,
    /// Its edits; a failure deletes every word said.
    pub counts: Counts,
    /// How long the clip lasts.
    pub sound_ms: u64,
    /// How long hearing it took.
    pub took_ms: u64,
    /// Milliseconds of hearing per second of sound; none for a clip shorter than 1 ms.
    pub ms_per_second: Option<u64>,
}

/// The totals of one recogniser in one language.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The recogniser's name.
    pub recogniser: String,
    /// The language's code.
    pub language: String,
    /// Clips heard or tried.
    pub clips: u64,
    /// Clips that came back with text.
    pub heard: u64,
    /// Clips refused, the clip itself or its request.
    pub refused: u64,
    /// Clips whose budget ran out.
    pub timed_out: u64,
    /// Clips that failed otherwise: unavailable, crashed, broken answer, error.
    pub failed: u64,
    /// The edits of every clip.
    pub counts: Counts,
    /// Word error rate, in thousandths.
    pub word_error_permille: Option<u64>,
    /// Decisive-word error rate, in thousandths.
    pub decisive_error_permille: Option<u64>,
    /// Decisive words dropped, in thousandths of the decisive words said.
    pub decisive_deletion_permille: Option<u64>,
    /// Mean milliseconds of hearing per second of sound, over clips heard.
    pub ms_per_second_mean: Option<u64>,
    /// The 95th percentile of the same (nearest rank).
    pub ms_per_second_p95: Option<u64>,
}

/// The whole report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// One row per language and recogniser, by language and then name.
    pub rows: Vec<Row>,
    /// Per language, the recognisers from best to worst: fewest decisive words dropped, then
    /// fewest decisive errors, then fewest decisive words added, then the lowest word error
    /// rate, then the fewest failures, then the fastest at the 95th percentile, then by name.
    pub order: BTreeMap<String, Vec<String>>,
    /// Every hearing, in the order heard.
    pub hearings: Vec<Hearing>,
}

impl Report {
    /// Totals hearings into rows and an order.
    #[must_use]
    pub fn from_hearings(hearings: Vec<Hearing>) -> Report {
        let mut grouped: BTreeMap<(&str, &str), Vec<&Hearing>> = BTreeMap::new();
        for hearing in &hearings {
            let key = (hearing.language.as_str(), hearing.recogniser.as_str());
            grouped.entry(key).or_default().push(hearing);
        }
        let rows: Vec<Row> = grouped.values().map(|group| row(group)).collect();
        let mut order: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
        for row in &rows {
            order.entry(row.language.clone()).or_default().push(row);
        }
        let order = order
            .into_iter()
            .map(|(language, mut rows)| {
                rows.sort_by_key(|row| rank(row));
                let names = rows.iter().map(|row| row.recogniser.clone()).collect();
                (language, names)
            })
            .collect();
        Report {
            rows,
            order,
            hearings,
        }
    }

    /// The report as pretty JSON.
    ///
    /// # Errors
    ///
    /// When it cannot be written, which a report of plain values never is.
    pub fn json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|error| error.to_string())
    }

    /// The rows and the order as a plain table.
    #[must_use]
    pub fn table(&self) -> String {
        let mut table = String::new();
        let header = [
            "language",
            "recogniser",
            "clips",
            "WER",
            "decisive",
            "decisive",
            "ms/s",
            "ms/s",
            "refused",
            "timed",
            "failed",
        ];
        let second = [
            "", "", "", "", "errors", "dropped", "mean", "p95", "", "out", "",
        ];
        for line in [header, second] {
            line_of(&mut table, &line.map(str::to_owned));
        }
        for row in &self.rows {
            line_of(&mut table, &cells(row));
        }
        for (language, names) in &self.order {
            let _infallible = writeln!(table, "\norder for {language}: {}", names.join(", "));
        }
        table
    }
}

/// The totals of one recogniser in one language.
fn row(group: &[&Hearing]) -> Row {
    let mut row = Row::default();
    let mut per_second: Vec<u64> = Vec::with_capacity(group.len());
    for hearing in group {
        row.recogniser.clone_from(&hearing.recogniser);
        row.language.clone_from(&hearing.language);
        row.clips = row.clips.saturating_add(1);
        row.counts.add(&hearing.counts);
        let counter = match hearing.outcome {
            Outcome::Heard => {
                per_second.extend(hearing.ms_per_second);
                &mut row.heard
            }
            Outcome::Failed(HearFailure::EmptyClip | HearFailure::Refused) => &mut row.refused,
            Outcome::Failed(HearFailure::TimedOut) => &mut row.timed_out,
            Outcome::Failed(
                HearFailure::Unavailable
                | HearFailure::Crashed
                | HearFailure::Broken
                | HearFailure::Error,
            ) => &mut row.failed,
            // A failure added to shruti-hear after this crate counts as failed.
            Outcome::Failed(_) => &mut row.failed,
        };
        *counter = counter.saturating_add(1);
    }
    row.word_error_permille = row.counts.word_error_permille();
    row.decisive_error_permille = row.counts.decisive_error_permille();
    row.decisive_deletion_permille = row.counts.decisive_deletion_permille();
    (row.ms_per_second_mean, row.ms_per_second_p95) = latencies(&mut per_second);
    row
}

/// The mean and the 95th percentile (nearest rank) of some values; none of none.
fn latencies(values: &mut [u64]) -> (Option<u64>, Option<u64>) {
    values.sort_unstable();
    let count = u64::try_from(values.len()).unwrap_or(u64::MAX);
    let total = values
        .iter()
        .fold(0_u64, |total, value| total.saturating_add(*value));
    let mean = total.checked_div(count);
    // Nearest rank: the ceiling of 95 % of the count, counted from 1.
    let rank = count.saturating_mul(95).saturating_add(99).checked_div(100);
    let index = rank
        .and_then(|rank| rank.checked_sub(1))
        .and_then(|index| usize::try_from(index).ok());
    let p95 = index.and_then(|index| values.get(index).copied());
    (mean, p95)
}

/// What a row is ranked by, smallest first. Decisive words heard that nobody said count even
/// where no decisive word was said, when the rates have nothing to divide by.
fn rank(row: &Row) -> (u64, u64, u64, u64, u64, u64, String) {
    let failures = row
        .refused
        .saturating_add(row.timed_out)
        .saturating_add(row.failed);
    (
        row.decisive_deletion_permille.unwrap_or(0),
        row.decisive_error_permille.unwrap_or(0),
        row.counts.decisive_insertions,
        row.word_error_permille.unwrap_or(0),
        failures,
        row.ms_per_second_p95.unwrap_or(u64::MAX),
        row.recogniser.clone(),
    )
}

/// A row's cells.
fn cells(row: &Row) -> [String; 11] {
    let number = |value: Option<u64>| value.map_or("-".to_owned(), |value| value.to_string());
    [
        row.language.clone(),
        row.recogniser.clone(),
        row.clips.to_string(),
        percent(row.word_error_permille),
        percent(row.decisive_error_permille),
        percent(row.decisive_deletion_permille),
        number(row.ms_per_second_mean),
        number(row.ms_per_second_p95),
        row.refused.to_string(),
        row.timed_out.to_string(),
        row.failed.to_string(),
    ]
}

/// Thousandths as a percentage with one decimal, such as `12.5%`; `-` for none.
fn percent(permille: Option<u64>) -> String {
    let Some(permille) = permille else {
        return "-".to_owned();
    };
    let whole = permille.checked_div(10).unwrap_or(0);
    let tenth = permille.checked_rem(10).unwrap_or(0);
    format!("{whole}.{tenth}%")
}

/// One line of the table: the first two cells left-aligned, the rest right-aligned.
fn line_of(table: &mut String, cells: &[String]) {
    const WIDTHS: [usize; 11] = [9, 16, 6, 8, 9, 9, 7, 7, 8, 6, 7];
    for (index, (cell, width)) in cells.iter().zip(WIDTHS).enumerate() {
        let _infallible = if index < 2 {
            write!(table, "{cell:<width$}")
        } else {
            write!(table, "{cell:>width$}")
        };
    }
    let trimmed = table.trim_end_matches(' ').len();
    table.truncate(trimmed);
    table.push('\n');
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn hearing(recogniser: &str, outcome: Outcome, counts: Counts, ms_per_second: u64) -> Hearing {
        Hearing {
            recogniser: recogniser.to_owned(),
            clip: "clip".to_owned(),
            language: "en".to_owned(),
            outcome,
            counts,
            sound_ms: 1_000,
            took_ms: ms_per_second,
            ms_per_second: Some(ms_per_second),
        }
    }

    fn counts(words: u64, errors: u64, decisive_deletions: u64) -> Counts {
        Counts {
            reference_words: words,
            substitutions: errors,
            decisive_words: 2,
            decisive_deletions,
            ..Counts::default()
        }
    }

    // covers: REQ-BENCH-005
    #[test]
    fn latencies_take_the_mean_and_the_nearest_rank_95th() {
        let mut values: Vec<u64> = (1..=20).rev().collect();
        assert_eq!(latencies(&mut values), (Some(10), Some(19)));
        assert_eq!(latencies(&mut [7]), (Some(7), Some(7)));
        assert_eq!(latencies(&mut []), (None, None));
    }

    // covers: REQ-BENCH-005
    #[test]
    fn failures_are_counted_by_kind_and_left_out_of_latency() {
        let report = Report::from_hearings(vec![
            hearing("a", Outcome::Heard, counts(4, 0, 0), 100),
            hearing(
                "a",
                Outcome::Failed(HearFailure::Refused),
                counts(4, 0, 0),
                5,
            ),
            hearing(
                "a",
                Outcome::Failed(HearFailure::TimedOut),
                counts(4, 0, 0),
                9_000,
            ),
            hearing(
                "a",
                Outcome::Failed(HearFailure::Crashed),
                counts(4, 0, 0),
                1,
            ),
        ]);
        let row = &report.rows[0];
        assert_eq!(
            (row.clips, row.heard, row.refused, row.timed_out, row.failed),
            (4, 1, 1, 1, 1)
        );
        assert_eq!(
            (row.ms_per_second_mean, row.ms_per_second_p95),
            (Some(100), Some(100))
        );
    }

    // covers: REQ-BENCH-007
    #[test]
    fn a_dropped_decisive_word_ranks_below_more_plain_errors() {
        let report = Report::from_hearings(vec![
            hearing("drops-not", Outcome::Heard, counts(10, 1, 1), 50),
            hearing("many-plain", Outcome::Heard, counts(10, 4, 0), 400),
            hearing("perfect-slow", Outcome::Heard, counts(10, 0, 0), 900),
        ]);
        assert_eq!(
            report.order["en"],
            ["perfect-slow", "many-plain", "drops-not"]
        );
    }

    // covers: REQ-BENCH-007, REQ-BENCH-008
    #[test]
    fn the_table_and_the_json_show_rates_and_names_only() {
        let report = Report::from_hearings(vec![hearing("a", Outcome::Heard, counts(8, 1, 0), 42)]);
        let table = report.table();
        assert!(table.contains("12.5%"), "{table}");
        assert!(table.contains("order for en: a"), "{table}");
        let json: serde_json::Value = serde_json::from_str(&report.json().unwrap()).unwrap();
        assert_eq!(json["rows"][0]["wordErrorPermille"], 125);
        assert_eq!(json["hearings"][0]["outcome"], "heard");
        assert_eq!(json["order"]["en"][0], "a");
    }

    #[test]
    fn percentages_have_one_decimal() {
        assert_eq!(percent(Some(0)), "0.0%");
        assert_eq!(percent(Some(1_234)), "123.4%");
        assert_eq!(percent(None), "-");
    }

    // covers: REQ-BENCH-007
    #[test]
    fn decisive_words_added_count_where_none_were_said() {
        // No decisive word said, so the rates have nothing to divide by; "not" added to every
        // clip must still rank below a recogniser that added nothing.
        let quiet = Counts {
            reference_words: 4,
            ..Counts::default()
        };
        let adds_not = Counts {
            reference_words: 4,
            insertions: 1,
            decisive_insertions: 1,
            ..Counts::default()
        };
        let clean = Counts {
            reference_words: 4,
            insertions: 1,
            ..Counts::default()
        };
        let report = Report::from_hearings(vec![
            hearing("adds-not", Outcome::Heard, adds_not, 10),
            hearing("adds-other", Outcome::Heard, clean, 10),
            hearing("perfect", Outcome::Heard, quiet, 10),
        ]);
        assert_eq!(
            report.order.get("en").map(Vec::as_slice),
            Some(
                [
                    "perfect".to_owned(),
                    "adds-other".to_owned(),
                    "adds-not".to_owned()
                ]
                .as_slice()
            )
        );
    }
}
