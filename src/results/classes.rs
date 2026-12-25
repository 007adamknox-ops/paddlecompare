//! What the name of a class tells: the boat, how many are in it, and whether a
//! line of a list is the heading of a class at all.

use super::words;
use crate::model::BoatClass;

const KAYAK: &[&str] = &["kayak", "kayaks", "kajak", "kajaks"];
const CANOE: &[&str] = &["canoe", "canoes", "canadier", "kanadier"];
const TWO: &[&str] = &["double", "doubles", "pair", "pairs", "tandem", "mixed"];
const TEAM: &[&str] = &["team", "teams"];

/// Who races in a class.
const WHO: &[&str] = &[
    "men",
    "mens",
    "man",
    "women",
    "womens",
    "woman",
    "ladies",
    "male",
    "female",
    "boys",
    "girls",
    "open",
    "junior",
    "juniors",
    "youth",
    "cadet",
    "cadets",
    "senior",
    "seniors",
    "veteran",
    "veterans",
    "vet",
    "vets",
    "master",
    "masters",
    "novice",
    "novices",
    "mini",
    "minis",
    "student",
    "students",
    "officials",
    "herren",
    "damen",
    "mannlich",
    "weiblich",
    "schuler",
    "schulerinnen",
    "jugend",
    "junioren",
    "juniorinnen",
    "senioren",
    "seniorinnen",
    "altersklasse",
    "hombre",
    "hombres",
    "mujer",
    "mujeres",
    "veterano",
    "veteranos",
    "hommes",
    "homme",
    "dames",
    "dame",
];

/// Part of a class or of the race.
const PART: &[&str] = &[
    "heat",
    "heats",
    "semi",
    "semis",
    "semifinal",
    "semifinals",
    "semifinalists",
    "quarterfinal",
    "quarterfinals",
    "final",
    "finals",
    "finalists",
    "qualification",
    "qualifying",
    "round",
    "division",
    "div",
    "premier",
    "prem",
    "sprint",
    "classic",
    "slalom",
    "wildwater",
    "downriver",
    "finale",
    "halbfinale",
    "vorlauf",
    "clasificatoria",
    "clasificatorias",
    "semifinale",
];

/// What may stand beside that and says nothing by itself.
const PLAIN: &[&str] = &[
    "results",
    "result",
    "provisional",
    "official",
    "unofficial",
    "class",
    "category",
    "event",
    "race",
    "group",
    "age",
    "over",
    "under",
    "years",
    "and",
    "of",
    "the",
    "boats",
    "boat",
    "crews",
    "entries",
    "starters",
    "competitors",
    "single",
    "singles",
    "individual",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "day",
    "page",
    "seite",
    "run",
    "runs",
    "lauf",
];

/// What a line that stands alone in a list is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    /// "K1 MEN DIV 2".
    Class,
    /// "Final": of the class above it.
    Part,
    /// "Provisional results": nothing begins here.
    Plain,
}

/// The words of a class's name, with "K 1" and "K-1" as one.
fn tokens(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in words(text) {
        let seats = matches!(&*word, "1" | "2" | "4");
        match all.last_mut() {
            Some(boat) if seats && matches!(&**boat, "k" | "c" | "mk" | "wk" | "mc" | "wc") => {
                *boat += &word;
            }
            _ => all.push(word),
        }
    }
    all
}

fn has(tokens: &[String], any: &[&str]) -> bool {
    tokens.iter().any(|t| any.contains(&&**t))
}

/// Boat and seats of "K1", "MK1", "K1MU16", "J16K1M" or "1K1M", but not of
/// "Park2" or "Classic2026".
fn code(word: &str) -> Option<(char, char)> {
    let letters: Vec<char> = word.chars().collect();
    let fits = |i: usize| {
        let before: String = letters[..i].iter().collect();
        let mut rest = before.chars();
        let known = matches!(
            &*before,
            "" | "nr" | "mx" | "jm" | "jw" | "sm" | "sw" | "vm" | "vw" | "3x"
        ) || rest.next().is_some_and(|c| {
            rest.as_str().len() < 3
                && rest.all(|c| c.is_ascii_digit())
                && (c.is_alphabetic() || before.len() == 1)
        });
        known && letters.get(i + 2).is_none_or(|c| !c.is_ascii_digit())
    };
    let pairs = letters.windows(2).enumerate();
    pairs
        .filter(|(i, w)| matches!(w, ['k' | 'c', '1' | '2' | '4']) && fits(*i))
        .map(|(_, w)| (w[0], w[1]))
        .next()
}

fn is_cross(word: &str) -> bool {
    word == "cross" || word.ends_with("x1") || word.ends_with("kx") || word.starts_with("kx1")
}

/// "J14", "U23" or "V40".
fn is_age_group(word: &str) -> bool {
    word.strip_prefix(['j', 'u', 'o', 'v'])
        .is_some_and(|n| (1..3).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()))
}

/// Whether `text` is no more than an age: "J14", or "S" for seniors.
pub(super) fn is_age(text: &str) -> bool {
    let words = words(text);
    matches!(words.as_slice(), [w] if is_age_group(w) || matches!(&**w, "s" | "m" | "v" | "j"))
}

/// The kind of boat of a class such as "MK1", "K1 Women U18", "WC2" or "Men's
/// Kayak". `None` if its name does not tell.
pub(super) fn boat(class: &str) -> Option<BoatClass> {
    let tokens = tokens(class);
    if tokens.iter().any(|t| is_cross(t)) {
        return Some(BoatClass::KayakCross);
    }
    if let Some(code) = tokens.iter().find_map(|t| code(t)) {
        return Some(match code {
            ('k', '1') => BoatClass::K1,
            ('c', '1') => BoatClass::C1,
            _ => BoatClass::Other,
        });
    }
    match (has(&tokens, KAYAK), has(&tokens, CANOE)) {
        (false, false) | (true, true) => None,
        _ if has(&tokens, TWO) => Some(BoatClass::Other),
        (true, _) => Some(BoatClass::K1),
        _ => Some(BoatClass::C1),
    }
}

/// How many people can be together in a line of this class: one if its name
/// does not tell.
pub(super) fn seats(class: &str) -> usize {
    let tokens = tokens(class);
    let boat = match tokens.iter().find_map(|t| code(t)) {
        Some((_, '4')) => 4,
        Some((_, '2')) => 2,
        None if has(&tokens, TWO) => 2,
        _ => 1,
    };
    let team = has(&tokens, TEAM) || tokens.iter().any(|t| t.starts_with("3x"));
    if team { 3 * boat } else { boat }
}

/// Reads a line that stands alone. `None` if there is anything in it that has
/// nothing to do with classes: it can be the name of a person or a club.
pub(super) fn line(text: &str) -> Option<Line> {
    let tokens = tokens(text);
    if tokens.is_empty() || tokens.len() > 10 {
        return None;
    }
    let mut line = Line::Plain;
    for token in &tokens {
        let token = &**token;
        let of = |lists: &[&[&str]]| lists.iter().any(|l| l.contains(&token));
        let number = token.trim_end_matches(char::is_alphabetic);
        let digits = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
        if of(&[WHO, KAYAK, CANOE, TWO, TEAM])
            || code(token).is_some()
            || is_cross(token)
            || is_age_group(token)
        {
            line = Line::Class;
        } else if of(&[PART]) {
            if line == Line::Plain {
                line = Line::Part;
            }
        } else if !(of(&[PLAIN])
            || token.chars().count() == 1
            // "2", "2026" and "1st".
            || digits && number.len() < 5 && matches!(&token[number.len()..], "" | "st" | "nd" | "rd" | "th"))
        {
            return None;
        }
    }
    Some(line)
}
