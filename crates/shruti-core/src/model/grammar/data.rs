//! Default data: the grammars shipped for English (`en`), Bangla (`bn`) and Spanish (`es`).
//!
//! Each list is a closed class as the Universal Dependencies guidelines tag it (DET, ADP, AUX,
//! PART with `Polarity=Neg`, CCONJ, SCONJ, PRON, NUM, INTJ for yes and no), written out whole
//! for the class, after the tagging of the UD English EWT, Bengali BRU and Spanish AnCora
//! treebanks (CC BY-SA 4.0). Choices that differ from a plain reading of the tags are said where
//! they are made, and in `docs/guide.md`. This is the only file of the core that names words of
//! a language outside tests.

use crate::model::grammar::{Grammar, GrammarDraft, HeadDirection, WordClass};

/// The codes of the languages shipped.
pub const CODES: [&str; 3] = ["en", "bn", "es"];

/// The draft shipped for a language's code.
#[must_use]
pub fn draft(code: &str) -> Option<GrammarDraft> {
    match code {
        "en" => Some(english()),
        "bn" => Some(bangla()),
        "es" => Some(spanish()),
        _ => None,
    }
}

/// The grammar shipped for a language's code.
#[must_use]
pub fn shipped(code: &str) -> Option<Grammar> {
    draft(code).map(|draft| Grammar::unchecked(&draft))
}

fn words(list: &str) -> Vec<String> {
    list.split_whitespace().map(str::to_owned).collect()
}

/// English. Possessive pronouns (PRON, `Poss=Yes`) are listed as determiners too, because they
/// open a noun phrase the way a determiner does. ADP leaves out the words that end a clause as
/// verb particles (`compound:prt`: "out", "up", "off", "down", "over", "away", "back").
/// Contracted negative auxiliaries are both AUX and the negator.
#[must_use]
pub fn english() -> GrammarDraft {
    GrammarDraft {
        head: HeadDirection::Initial,
        words: vec![
            (
                WordClass::Determiner,
                words(
                    "a an the this that these those no any some every each all both either \
                     neither another such what which whatever whichever whose half my your his \
                     her its our their",
                ),
            ),
            (
                WordClass::Adposition,
                words(
                    "of in on at by for with from to into onto under about between through \
                     during without within along across behind below beneath beside besides \
                     against among amid around toward towards upon via per than despite except \
                     underneath throughout unlike",
                ),
            ),
            (
                WordClass::Auxiliary,
                words(
                    "be am is are was were been being have has had having do does did will \
                     would shall should can could may might must isn't aren't wasn't weren't \
                     hasn't haven't hadn't doesn't don't didn't won't wouldn't shan't \
                     shouldn't can't cannot couldn't mightn't mustn't",
                ),
            ),
            (
                WordClass::Negator,
                words(
                    "not never isn't aren't wasn't weren't hasn't haven't hadn't doesn't \
                     don't didn't won't wouldn't shan't shouldn't can't cannot couldn't \
                     mightn't mustn't",
                ),
            ),
            (WordClass::Coordinator, words("and or but nor yet plus")),
            (
                WordClass::Subordinator,
                words(
                    "that if because while although though whereas unless whether since as \
                     when where until once whenever wherever",
                ),
            ),
            (
                WordClass::Pronoun,
                words(
                    "i me mine myself you yours yourself yourselves he him his himself she her \
                     hers herself it its itself we us ours ourselves they them theirs \
                     themselves this that these those who whom whose which what there one ones \
                     something anything nothing everything someone anyone everyone somebody \
                     anybody nobody everybody none",
                ),
            ),
            (
                WordClass::Number,
                words(
                    "zero one two three four five six seven eight nine ten eleven twelve \
                     thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty \
                     thirty forty fifty sixty seventy eighty ninety hundred thousand million \
                     billion",
                ),
            ),
            (WordClass::Answer, words("yes no yeah yep nope")),
            (
                WordClass::NeedsHead,
                words("left right upper lower inner outer northern southern eastern western"),
            ),
        ],
        case_endings: Vec::new(),
        stop: ".".to_owned(),
    }
}

/// Bangla, head-final: postpositions, and the verb and its negator at the end of the clause.
/// The locative and objective endings written on the word are case endings. Copulas and the
/// verbs of being that UD tags VERB in some treebanks (আছে, যায় as a passive) are AUX here.
#[must_use]
pub fn bangla() -> GrammarDraft {
    GrammarDraft {
        head: HeadDirection::Final,
        words: vec![
            (
                WordClass::Determiner,
                words(
                    "এই ওই ঐ সেই কোনো কোন প্রতি প্রত্যেক সব সকল সমস্ত একটি একটা কিছু অনেক \
                     কয়েকটি কয়েকটা অন্য অন্যান্য উক্ত",
                ),
            ),
            (
                WordClass::Adposition,
                words(
                    "থেকে হতে দিয়ে দিয়া সাথে সঙ্গে জন্য জন্যে মধ্যে ভিতরে ভেতরে উপর উপরে নিচে নীচে \
                     পাশে কাছে দিকে পর্যন্ত ছাড়া বাদে মতো মত দ্বারা কর্তৃক বিনা নিকট সম্পর্কে \
                     বিষয়ে",
                ),
            ),
            (
                WordClass::Auxiliary,
                words(
                    "আছে আছেন আছি ছিল ছিলো ছিলেন হয় হন হয়েছে হয়েছিল হবে হচ্ছে হলো হল যায় গেছে \
                     থাকে রয়েছে",
                ),
            ),
            (WordClass::Negator, words("না নেই নি নয় নাই")),
            (
                WordClass::Coordinator,
                words("এবং ও আর কিন্তু অথবা বা কিংবা অথচ তবে"),
            ),
            (
                WordClass::Subordinator,
                words("যে যদি কারণ যখন যেহেতু যাতে যদিও যেন"),
            ),
            (
                WordClass::Pronoun,
                words(
                    "আমি আমরা তুমি তোমরা আপনি আপনারা সে তারা তিনি তাঁরা এটি এটা ওটা সেটা সেটি \
                     এগুলো সেগুলো কেউ যা যিনি",
                ),
            ),
            (
                WordClass::Number,
                words("এক দুই তিন চার পাঁচ ছয় সাত আট দশ বিশ শত একশো হাজার লাখ"),
            ),
            (WordClass::Answer, words("হ্যাঁ না জি")),
            (
                WordClass::NeedsHead,
                words("বাম বাঁ ডান উপরের নিচের ভেতরের বাইরের"),
            ),
        ],
        case_endings: words("য় তে কে"),
        stop: "।".to_owned(),
    }
}

/// Spanish, head-initial. Sides follow their noun, so no word needs a head after it. The
/// clitic pronouns "lo", "la", "los", "las" are articles as well.
#[must_use]
pub fn spanish() -> GrammarDraft {
    GrammarDraft {
        head: HeadDirection::Initial,
        words: vec![
            (
                WordClass::Determiner,
                words(
                    "el la los las lo un una unos unas este esta estos estas ese esa esos esas \
                     aquel aquella aquellos aquellas mi mis tu tus su sus nuestro nuestra \
                     nuestros nuestras ningún ninguna algún alguna algunos algunas cada todo \
                     toda todos todas otro otra otros otras varios varias cualquier",
                ),
            ),
            (
                WordClass::Adposition,
                words(
                    "a ante bajo con contra de desde durante en entre hacia hasta mediante \
                     para por según sin sobre tras al del",
                ),
            ),
            (
                WordClass::Auxiliary,
                words(
                    "ser es son era eran fue fueron sido siendo estar está están estaba \
                     estaban estuvo estado haber ha han había habían hay hubo habido",
                ),
            ),
            (WordClass::Negator, words("no ni nunca jamás tampoco")),
            (WordClass::Coordinator, words("y e o u pero sino")),
            (
                WordClass::Subordinator,
                words("que porque si cuando aunque como mientras donde pues"),
            ),
            (
                WordClass::Pronoun,
                words(
                    "yo tú él ella usted nosotros nosotras vosotros vosotras ellos ellas \
                     ustedes me te se nos os le les lo la los las esto eso aquello algo nada \
                     alguien nadie ninguno quien",
                ),
            ),
            (
                WordClass::Number,
                words(
                    "cero uno dos tres cuatro cinco seis siete ocho nueve diez once doce \
                     veinte treinta cien ciento mil",
                ),
            ),
            (WordClass::Answer, words("sí no")),
        ],
        case_endings: Vec::new(),
        stop: ".".to_owned(),
    }
}
