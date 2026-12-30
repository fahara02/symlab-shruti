//! The Bengali to Latin table and the sound key.

/// The nukta, which this crate reads together with the letter before it.
const NUKTA: char = '\u{09BC}';
/// The virama (hasant), which joins two consonants.
const VIRAMA: char = '\u{09CD}';
/// The digits as keys.
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// The Latin spelling of a Bengali letter or sign; `None` for any other character.
const fn bengali_letter(character: char) -> Option<&'static str> {
    let latin = match character {
        'অ' | 'আ' | 'া' => "a",
        'ই' | 'ঈ' | 'ি' | 'ী' => "i",
        'উ' | 'ঊ' | 'ু' | 'ূ' => "u",
        'ঋ' | 'ৃ' => "ri",
        'এ' | 'ে' => "e",
        'ঐ' | 'ৈ' => "oi",
        'ও' | 'ো' => "o",
        'ঔ' | 'ৌ' => "ou",
        'ক' => "k",
        'খ' => "kh",
        'গ' => "g",
        'ঘ' => "gh",
        'ঙ' | 'ং' => "ng",
        'চ' => "ch",
        'ছ' => "chh",
        'জ' | 'য' => "j",
        'ঝ' => "jh",
        'ঞ' | 'ণ' | 'ন' => "n",
        'ট' | 'ত' | 'ৎ' => "t",
        'ঠ' | 'থ' => "th",
        'ড' | 'দ' => "d",
        'ঢ' | 'ধ' => "dh",
        'প' => "p",
        'ফ' => "ph",
        'ব' => "b",
        'ভ' => "bh",
        'ম' => "m",
        'র' => "r",
        'ল' => "l",
        'শ' | 'ষ' => "sh",
        'স' => "s",
        'হ' | 'ঃ' => "h",
        'ঁ' | '্' | '\u{09D7}' => "",
        _ => return None,
    };
    Some(latin)
}

/// The Latin spelling of a letter followed by a nukta: `ড়` is `r`, `ঢ়` `rh`, `য়` `y`; any
/// other letter keeps its own.
fn with_nukta(character: char) -> Option<&'static str> {
    match character {
        'ড' => Some("r"),
        'ঢ' => Some("rh"),
        'য' => Some("y"),
        other => bengali_letter(other),
    }
}

/// A Latin spelling of `text`: each Bengali letter and sign by a fixed table, every other
/// character as it is. The inherent vowel is not written (`কলম` is `klm`); vowel signs and
/// independent vowels are (`ঢাকা` is `dhaka`). The table, in short: `ক খ গ ঘ ঙ` are
/// `k kh g gh ng`, `চ ছ জ ঝ ঞ` `ch chh j jh n`, `ট ঠ ড ঢ ণ` and `ত থ দ ধ ন` `t th d dh n`,
/// `প ফ ব ভ ম` `p ph b bh m`, `য র ল` `j r l` (`y` after a virama), `শ ষ স হ` `sh sh s h`,
/// `ড় ঢ় য়` `r rh y`, `ৎ` `t`, `ং` `ng`, `ঃ` `h`; the vowels `a i u ri e oi o ou`, long and
/// short alike; candrabindu and virama are not written.
#[must_use]
pub fn transliterate(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous = '\0';
    let mut letters = text.chars().peekable();
    while let Some(character) = letters.next() {
        let nukta = letters.next_if_eq(&NUKTA).is_some();
        let latin = if nukta {
            with_nukta(character)
        } else if character == 'য' && previous == VIRAMA {
            Some("y")
        } else {
            bengali_letter(character)
        };
        match latin {
            Some(spelling) => out.push_str(spelling),
            None if character == NUKTA => {}
            None => out.push(character),
        }
        previous = character;
    }
    out
}

/// The sound key of a text: [`transliterate`]d, then reduced to a consonant skeleton. Only the
/// ASCII letters (in either case) and digits of the Latin spelling count; everything else is
/// dropped. From left to right:
///
/// - a vowel (`a e i o u y`) is `A` as the first letter and dropped elsewhere;
/// - `w` and `h` are `W` and `H` as the first letter before a vowel, dropped elsewhere;
/// - `ph` is `F`, `sh` `S`, `ch` `C`, `ck` `K`, `ng` `N`;
/// - `c` is `S` before `e i y`, else `K`; `q` is `K`, `x` `KS`, `z` `J`, `v` `B`;
/// - every other consonant is itself, uppercase, and an `h` after a consonant is dropped (so
///   `kh` is `K`, `dh` `D`, `bh` `B`);
/// - a digit is itself;
/// - a sound equal to the one before it is not written twice.
///
/// So `Dhaka`, `ঢাকা` and `Dakha` are `DK`; `turbine-7` is `TRBN7`.
#[must_use]
pub fn sound_key(text: &str) -> String {
    let letters: Vec<char> = transliterate(text)
        .chars()
        .map(|character| character.to_ascii_lowercase())
        .filter(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
        .collect();
    let mut key = String::new();
    let mut at = 0_usize;
    while at < letters.len() {
        let (sound, used) = sound_at(&letters, at);
        for character in sound.chars() {
            if !key.ends_with(character) {
                key.push(character);
            }
        }
        at = at.saturating_add(used.max(1));
    }
    key
}

/// True for the letters counted as vowels.
const fn is_vowel(character: char) -> bool {
    matches!(character, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// The sound of the letters at `at` and how many letters it used.
fn sound_at(letters: &[char], at: usize) -> (&'static str, usize) {
    let current = letters.get(at).copied().unwrap_or('\0');
    let next = letters.get(at.saturating_add(1)).copied().unwrap_or('\0');
    if let Some(digit) = current.to_digit(10) {
        let index = usize::try_from(digit).unwrap_or(0);
        return (DIGITS.get(index).copied().unwrap_or(""), 1);
    }
    if is_vowel(current) {
        return (if at == 0 { "A" } else { "" }, 1);
    }
    if matches!(current, 'w' | 'h') {
        let kept = at == 0 && is_vowel(next);
        return (if kept { upper(current) } else { "" }, 1);
    }
    let (sound, used) = consonant(current, next);
    let after = letters.get(at.saturating_add(used)).copied();
    (
        sound,
        if after == Some('h') {
            used.saturating_add(1)
        } else {
            used
        },
    )
}

/// The sound of a consonant given the letter after it, and the letters it used.
fn consonant(current: char, next: char) -> (&'static str, usize) {
    match (current, next) {
        ('p', 'h') => ("F", 2),
        ('s', 'h') => ("S", 2),
        ('c', 'h') => ("C", 2),
        ('c', 'k') => ("K", 2),
        ('n', 'g') => ("N", 2),
        ('c', 'e' | 'i' | 'y') => ("S", 1),
        ('c' | 'q', _) => ("K", 1),
        ('x', _) => ("KS", 1),
        ('z', _) => ("J", 1),
        ('v', _) => ("B", 1),
        (other, _) => (upper(other), 1),
    }
}

/// A consonant as its own sound.
const fn upper(character: char) -> &'static str {
    match character {
        'b' => "B",
        'd' => "D",
        'f' => "F",
        'g' => "G",
        'h' => "H",
        'j' => "J",
        'k' => "K",
        'l' => "L",
        'm' => "M",
        'n' => "N",
        'p' => "P",
        'r' => "R",
        's' => "S",
        't' => "T",
        'w' => "W",
        _ => "",
    }
}
