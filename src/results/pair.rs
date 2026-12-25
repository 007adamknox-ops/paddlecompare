//! Which line of a results list belongs to which clip, as far as names,
//! classes and times tell.

use super::{Entry, List};
use crate::model::{BoatClass, OfficialStatus};

/// What is known about a clip.
pub struct Mine<'a> {
    /// The paddler, or else what the clip is called.
    pub name: &'a str,
    pub class: BoatClass,
    /// Start to finish, measured in the video.
    pub seconds: Option<f64>,
    /// The run of the list it has already, which stays.
    pub has: Option<(usize, usize)>,
}

/// The words of `text` in lower case and without accents, so that "EXAMPLE,
/// Zoë" and "zoe example" have the same ones.
pub fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ď' | 'đ' | 'ð' => "d",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ĥ' | 'ħ' => "h",
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ķ' => "k",
            'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'œ' => "oe",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
            'ß' => "ss",
            'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
            'þ' => "th",
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ŵ' => "w",
            'ý' | 'ÿ' | 'ŷ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            // Accents that are signs of their own, and "O'Test".
            '\u{300}'..='\u{36f}' | '\'' | '’' => "",
            c if c.is_alphanumeric() => {
                if let Some(word) = words.last_mut() {
                    word.push(c);
                }
                continue;
            }
            _ => {
                words.push(String::new());
                continue;
            }
        };
        if let Some(word) = words.last_mut() {
            *word += plain;
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// The kind of boat of a class such as "MK1", "K1 Women U18" or "WC2". `None`
/// if its name does not tell.
fn boat(class: &str) -> Option<BoatClass> {
    let words = words(class);
    if words
        .iter()
        .any(|w| w == "cross" || w.ends_with("x1") || w.ends_with("kx"))
    {
        return Some(BoatClass::KayakCross);
    }
    let letters: Vec<char> = words.concat().chars().collect();
    letters.windows(2).find_map(|w| match w {
        ['k', '1'] => Some(BoatClass::K1),
        ['c', '1'] => Some(BoatClass::C1),
        ['k' | 'c', '2' | '4'] => Some(BoatClass::Other),
        _ => None,
    })
}

/// A short text with the name of a class in it, and not a race or a date.
pub(super) fn is_class(text: &str) -> bool {
    boat(text).is_some() && words(text).len() <= 3
}

/// One person a boat, and not three of them in a team.
pub(super) fn is_single(class: &str) -> bool {
    boat(class).is_some_and(|b| b != BoatClass::Other)
        && !words(class)
            .iter()
            .any(|w| w.starts_with('3') || w.starts_with("team"))
}

/// How well a boat's crew fits a name: 2 = the same names, 1 = one has more
/// names than the other, 0 = not at all.
fn fit(entry: &Entry, name: &[String]) -> u8 {
    let has = |all: &[String], some: &[String]| some.iter().all(|w| all.contains(w));
    let same = |a: &[String], b: &[String]| has(a, b) && has(b, a);
    let each: Vec<Vec<String>> = entry.names.iter().map(|n| words(n)).collect();
    let crew = each.concat();
    if name.is_empty() || crew.is_empty() {
        0
    } else if same(&crew, name) || each.iter().any(|n| same(n, name)) {
        2
    } else if has(&crew, name) || each.iter().any(|n| n.len() > 1 && has(name, n)) {
        1
    } else {
        0
    }
}

/// The boat with this clip's paddler, if there is no doubt who is meant.
fn find(list: &List, clip: &Mine) -> Option<usize> {
    let name = words(clip.name);
    let fits: Vec<(usize, u8)> = list
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| boat(&e.class).is_none_or(|b| b == clip.class))
        .map(|(i, e)| (i, fit(e, &name)))
        .filter(|(_, fit)| *fit > 0)
        .collect();
    let best = fits.iter().map(|(_, fit)| *fit).max()?;
    let mut found = fits.iter().filter(|(_, fit)| *fit == best).map(|(i, _)| *i);
    let first = found.next()?;
    let crew = |i: usize| words(&list.entries[i].crew());
    found.all(|i| crew(i) == crew(first)).then_some(first)
}

/// How far a measured time may be from the one in the list, in seconds: a
/// camera may have seen no more than a part of the course.
fn near(measured: f64) -> f64 {
    (measured * 0.05).max(3.0)
}

/// Clips whose times are this close may be one run seen by two cameras.
const SAME_RUN: f64 = 0.2;

/// The runs that fit the clips of one boat best when all are looked at
/// together, so that a clip does not take the run of another one that is only
/// a little nearer. Both are `(which, seconds)`, the fastest first; the answer
/// is a run for each clip.
fn together(clips: &[(usize, f64)], runs: &[(usize, f64)]) -> Vec<Option<usize>> {
    // How far off the first clips are with the first runs, squared and added
    // up, and what they get.
    let none = (0.0, Vec::new());
    let mut before = vec![none.clone()];
    for clip in clips {
        let (off, mut found) = before[before.len() - 1].clone();
        found.push(None);
        before.push((off + near(clip.1).powi(2), found));
    }
    for (run, seconds) in runs {
        let mut now = before.clone();
        for last in 1..=clips.len() {
            // Without this clip.
            let (off, mut found) = now[last - 1].clone();
            found.push(None);
            let mut best = (off + near(clips[last - 1].1).powi(2), found);
            // This run is for `first..last`: one clip, or several of one run.
            for first in (0..last).rev() {
                let these = &clips[first..last];
                let apart = |c: &(usize, f64)| (c.1 - seconds).abs();
                if these[these.len() - 1].1 - these[0].1 > SAME_RUN
                    || these.iter().any(|c| apart(c) > near(c.1))
                {
                    break;
                }
                let (off, mut found) = before[first].clone();
                let more: f64 = these.iter().map(|c| apart(c).powi(2)).sum();
                // Two runs, if one second off is enough for that.
                let off = off + more + (these.len() - 1) as f64;
                found.resize(last, Some(*run));
                if off < best.0 {
                    best = (off, found);
                }
            }
            if before[last].0 < best.0 {
                best = before[last].clone();
            }
            now[last] = best;
        }
        before = now;
    }
    before.pop().unwrap_or(none).1
}

/// Proposes a run of the list for every clip: its place among the entries, and
/// among the runs there.
pub fn propose(list: &List, clips: &[Mine]) -> Vec<Option<(usize, usize)>> {
    let boats: Vec<Option<usize>> = clips.iter().map(|c| find(list, c)).collect();
    let mut found: Vec<Option<(usize, usize)>> = clips.iter().map(|c| c.has).collect();
    // By the time first.
    for (boat, entry) in list.entries.iter().enumerate() {
        let sorted = |mut times: Vec<(usize, f64)>| {
            times.sort_by(|a, b| a.1.total_cmp(&b.1));
            times
        };
        let mine = clips.iter().zip(&boats).enumerate();
        let mine = sorted(
            mine.filter(|(_, (c, b))| c.has.is_none() && **b == Some(boat))
                .filter_map(|(i, (c, _))| Some((i, c.seconds?)))
                .collect(),
        );
        if mine.is_empty() {
            continue;
        }
        let runs = entry.runs.iter().enumerate();
        let runs = sorted(
            runs.filter(|(run, _)| !found.contains(&Some((boat, *run))))
                .filter_map(|(run, r)| Some((run, r.seconds?)))
                .collect(),
        );
        for ((clip, _), run) in mine.iter().zip(together(&mine, &runs)) {
            found[*clip] = run.map(|run| (boat, run));
        }
    }
    // The other clips are the other runs, one after the other.
    for (i, boat) in boats.iter().enumerate() {
        if let (None, Some(boat)) = (found[i], *boat) {
            let runs = list.entries[boat].runs.iter().enumerate();
            found[i] = runs
                .filter(|(_, r)| r.status != OfficialStatus::DidNotStart)
                .map(|(run, _)| (boat, run))
                .find(|run| !found.contains(&Some(*run)));
        }
    }
    found
}
