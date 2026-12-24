//! Settling live words. Words stand still once two readings in a row agree on them; a reading
//! that disagrees with settled words does not move them back. Words are never dropped for being
//! repeated: people say "no no".

use crate::base::spoken::Spoken;
use crate::model::words::words_of;

/// The live words of one part.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LiveReading {
    settled: Vec<String>,
    last: Vec<String>,
}

impl LiveReading {
    /// Takes a new reading; returns the settled words and those after them.
    pub fn read(&mut self, text: &Spoken) -> (Spoken, Spoken) {
        let reading: Vec<String> = words_of(text.as_str())
            .into_iter()
            .map(str::to_owned)
            .collect();
        let agreed = common_prefix(&self.last, &reading);
        let keeps_settled = reading.get(..self.settled.len()) == Some(&self.settled[..]);
        if keeps_settled && agreed > self.settled.len() {
            self.settled = reading
                .get(..agreed)
                .map(<[String]>::to_vec)
                .unwrap_or_default();
        }
        let moving_from = if keeps_settled {
            self.settled.len()
        } else {
            common_prefix(&self.settled, &reading)
        };
        let moving = reading.get(moving_from..).unwrap_or(&[]).join(" ");
        self.last = reading;
        (Spoken::new(self.settled.join(" ")), Spoken::new(moving))
    }
}

impl std::fmt::Debug for LiveReading {
    /// Counts only: the words are private text (guarantee 12).
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveReading")
            .field("settled_words", &self.settled.len())
            .field("last_words", &self.last.len())
            .finish()
    }
}

/// The number of leading words two readings share.
fn common_prefix(first: &[String], second: &[String]) -> usize {
    first
        .iter()
        .zip(second)
        .take_while(|(one, other)| one == other)
        .count()
}

#[cfg(test)]
mod tests {
    use super::LiveReading;
    use crate::base::spoken::Spoken;

    fn read(live: &mut LiveReading, text: &str) -> (String, String) {
        let (settled, moving) = live.read(&Spoken::new(text.to_owned()));
        (settled.as_str().to_owned(), moving.as_str().to_owned())
    }

    // covers: REQ-LIVE-001
    #[test]
    fn words_settle_when_two_readings_agree() {
        let mut live = LiveReading::default();
        assert_eq!(
            read(&mut live, "the left"),
            (String::new(), "the left".to_owned())
        );
        assert_eq!(
            read(&mut live, "the left kid"),
            ("the left".to_owned(), "kid".to_owned())
        );
        assert_eq!(
            read(&mut live, "the lift engine"),
            ("the left".to_owned(), "lift engine".to_owned())
        );
    }

    #[test]
    fn repeated_words_are_kept() {
        let mut live = LiveReading::default();
        let _ = read(&mut live, "no no");
        assert_eq!(read(&mut live, "no no water").0, "no no");
    }
}
