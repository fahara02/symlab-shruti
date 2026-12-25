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

/// A draft from lists of words written apart by spaces.
fn built(
    head: HeadDirection,
    lists: &[(WordClass, &str)],
    endings: [&str; 3],
    stop: &str,
) -> GrammarDraft {
    let [cases, genitives, ambiguous] = endings;
    GrammarDraft {
        head,
        words: lists
            .iter()
            .map(|(class, list)| (*class, words(list)))
            .collect(),
        case_endings: words(cases),
        genitive_endings: words(genitives),
        ambiguous_endings: words(ambiguous),
        stop: stop.to_owned(),
    }
}

const EN_DETERMINER: &str = "a an the this that these those no any some every each all both \
    either neither another such what which whatever whichever whose half my your his her its \
    our their";
const EN_ADPOSITION: &str = "of in on at by for with from to into onto under about between \
    through during without within along across behind below beneath beside besides against \
    among amid around toward towards upon via per than despite except underneath throughout \
    unlike";
const EN_AUXILIARY: &str = "be am is are was were been being have has had having do does did \
    will would shall should can could may might must isn't aren't wasn't weren't hasn't \
    haven't hadn't doesn't don't didn't won't wouldn't shan't shouldn't can't cannot couldn't \
    mightn't mustn't";
const EN_NEGATOR: &str = "not never isn't aren't wasn't weren't hasn't haven't hadn't doesn't \
    don't didn't won't wouldn't shan't shouldn't can't cannot couldn't mightn't mustn't";
const EN_COORDINATOR: &str = "and or but nor yet plus";
const EN_SUBORDINATOR: &str = "that if because while although though whereas unless whether \
    since as when where until once whenever wherever";
const EN_PRONOUN: &str = "i me mine myself you yours yourself yourselves he him his himself \
    she her hers herself it its itself we us ours ourselves they them theirs themselves this \
    that these those who whom whose which what there one ones something anything nothing \
    everything someone anyone everyone somebody anybody nobody everybody none";
const EN_NUMBER: &str = "zero one two three four five six seven eight nine ten eleven twelve \
    thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty thirty forty fifty \
    sixty seventy eighty ninety hundred thousand million billion";
const EN_ANSWER: &str = "yes no yeah yep nope";
const EN_NEEDS_HEAD: &str = "left right upper lower inner outer northern southern eastern western";

const BN_DETERMINER: &str = "এই ওই ঐ সেই কোনো কোন প্রতি প্রত্যেক সব সকল সমস্ত একটি একটা কিছু \
    অনেক কয়েকটি কয়েকটা অন্য অন্যান্য উক্ত";
const BN_ADPOSITION: &str = "থেকে হতে দিয়ে দিয়া সাথে সঙ্গে জন্য জন্যে মধ্যে ভিতরে ভেতরে উপর \
    উপরে নিচে নীচে পাশে কাছে দিকে পর্যন্ত ছাড়া বাদে মতো মত দ্বারা কর্তৃক বিনা নিকট সম্পর্কে \
    বিষয়ে";
const BN_AUXILIARY: &str = "আছে আছেন আছি ছিল ছিলো ছিলেন হয় হন হয়েছে হয়েছিল হবে হচ্ছে হলো হল \
    যায় গেছে থাকে রয়েছে";
const BN_NEGATOR: &str = "না নেই নি নয় নাই";
const BN_COORDINATOR: &str = "এবং ও আর কিন্তু অথবা বা কিংবা অথচ তবে";
const BN_SUBORDINATOR: &str = "যে যদি কারণ যখন যেহেতু যাতে যদিও যেন";
const BN_PRONOUN: &str = "আমি আমরা তুমি তোমরা আপনি আপনারা সে তারা তিনি তাঁরা এটি এটা ওটা সেটা \
    সেটি এগুলো সেগুলো কেউ যা যিনি";
const BN_NUMBER: &str = "এক দুই তিন চার পাঁচ ছয় সাত আট দশ বিশ শত একশো হাজার লাখ";
const BN_ANSWER: &str = "হ্যাঁ না জি";
const BN_NEEDS_HEAD: &str = "বাম বাঁ ডান উপরের নিচের ভেতরের বাইরের";

const ES_DETERMINER: &str = "el la los las lo un una unos unas este esta estos estas ese esa \
    esos esas aquel aquella aquellos aquellas mi mis tu tus su sus nuestro nuestra nuestros \
    nuestras ningún ninguna algún alguna algunos algunas cada todo toda todos todas otro otra \
    otros otras varios varias cualquier";
const ES_ADPOSITION: &str = "a ante bajo con contra de desde durante en entre hacia hasta \
    mediante para por según sin sobre tras al del";
const ES_AUXILIARY: &str = "ser es son era eran fue fueron sido siendo estar está están estaba \
    estaban estuvo estado haber ha han había habían hay hubo habido";
const ES_NEGATOR: &str = "no ni nunca jamás tampoco";
const ES_COORDINATOR: &str = "y e o u pero sino";
const ES_SUBORDINATOR: &str = "que porque si cuando aunque como mientras donde pues";
const ES_PRONOUN: &str = "yo tú él ella usted nosotros nosotras vosotros vosotras ellos ellas \
    ustedes me te se nos os le les lo la los las esto eso aquello algo nada alguien nadie \
    ninguno quien";
const ES_NUMBER: &str = "cero uno dos tres cuatro cinco seis siete ocho nueve diez once doce \
    veinte treinta cien ciento mil";
const ES_ANSWER: &str = "sí no";

/// English. Possessive pronouns (PRON, `Poss=Yes`) are listed as determiners too, because they
/// open a noun phrase the way a determiner does. ADP leaves out the words that end a clause as
/// verb particles (`compound:prt`: "out", "up", "off", "down", "over", "away", "back").
/// Contracted negative auxiliaries are both AUX and the negator.
#[must_use]
pub fn english() -> GrammarDraft {
    built(
        HeadDirection::Initial,
        &[
            (WordClass::Determiner, EN_DETERMINER),
            (WordClass::Adposition, EN_ADPOSITION),
            (WordClass::Auxiliary, EN_AUXILIARY),
            (WordClass::Negator, EN_NEGATOR),
            (WordClass::Coordinator, EN_COORDINATOR),
            (WordClass::Subordinator, EN_SUBORDINATOR),
            (WordClass::Pronoun, EN_PRONOUN),
            (WordClass::Number, EN_NUMBER),
            (WordClass::Answer, EN_ANSWER),
            (WordClass::NeedsHead, EN_NEEDS_HEAD),
        ],
        ["", "", ""],
        ".",
    )
}

/// Bangla, head-final: postpositions, and the verb and its negator at the end of the clause.
/// The locative and objective endings written on the word are case endings; the genitive
/// ending (-র, -এর) marks a word that modifies a head after it. The locative -এ written as the
/// vowel sign ে is also how verbs end, so it is ambiguous: it proves neither a case nor a
/// verb. Copulas and the verbs of being that UD tags VERB in some treebanks (আছে, যায় as a
/// passive) are AUX here.
#[must_use]
pub fn bangla() -> GrammarDraft {
    built(
        HeadDirection::Final,
        &[
            (WordClass::Determiner, BN_DETERMINER),
            (WordClass::Adposition, BN_ADPOSITION),
            (WordClass::Auxiliary, BN_AUXILIARY),
            (WordClass::Negator, BN_NEGATOR),
            (WordClass::Coordinator, BN_COORDINATOR),
            (WordClass::Subordinator, BN_SUBORDINATOR),
            (WordClass::Pronoun, BN_PRONOUN),
            (WordClass::Number, BN_NUMBER),
            (WordClass::Answer, BN_ANSWER),
            (WordClass::NeedsHead, BN_NEEDS_HEAD),
        ],
        ["য় তে কে", "ের ার ির ীর ুর ূর োর ৌর", "ে"],
        "।",
    )
}

/// Spanish, head-initial. Sides follow their noun, so no word needs a head after it. The
/// clitic pronouns "lo", "la", "los", "las" are articles as well.
#[must_use]
pub fn spanish() -> GrammarDraft {
    built(
        HeadDirection::Initial,
        &[
            (WordClass::Determiner, ES_DETERMINER),
            (WordClass::Adposition, ES_ADPOSITION),
            (WordClass::Auxiliary, ES_AUXILIARY),
            (WordClass::Negator, ES_NEGATOR),
            (WordClass::Coordinator, ES_COORDINATOR),
            (WordClass::Subordinator, ES_SUBORDINATOR),
            (WordClass::Pronoun, ES_PRONOUN),
            (WordClass::Number, ES_NUMBER),
            (WordClass::Answer, ES_ANSWER),
        ],
        ["", "", ""],
        ".",
    )
}
