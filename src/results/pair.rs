//! Which line of a results list belongs to which clip, as far as names,
//! classes and times tell.

use super::{Entry, List, Run};
use crate::model::{BoatClass, OfficialResult, OfficialStatus};

/// What is known about a clip.
pub struct Mine<'a> {
    /// The paddler, or else what the clip is called.
    pub name: &'a str,
    pub class: BoatClass,
    /// Start to finish, measured in the video.
    pub seconds: Option<f64>,
    /// The race gives penalties.
    pub slalom: bool,
    /// The run of the list it has already, which stays.
    pub has: Option<(usize, usize)>,
}

/// A run of the list for a clip: the place of the boat among the entries, and
/// of the run there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offer {
    pub run: (usize, usize),
    /// What the user should look at before keeping it.
    pub doubt: Option<Doubt>,
}

/// Why an offer may be wrong, the most important first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doubt {
    /// The name in the list is not quite the same.
    Name,
    /// The list does not say what class this is.
    Class,
    /// It can be another run of the same boat.
    Run,
    /// A slalom run without a word about penalties.
    Penalties,
}

/// Where a result that a clip has already is in a list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kept {
    Here((usize, usize)),
    /// It is from this race, but not one of this paddler.
    NotTheirs,
    /// It is from another race.
    Elsewhere,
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

/// A boat with this many lines in the list is not one boat.
const MAX_LINES: usize = 20;

/// The words of everyone's name in a boat, without what is in brackets.
fn crew(entry: &Entry) -> Vec<Vec<String>> {
    let names = entry.names.iter().map(|name| {
        let mut inside = 0;
        let outside = |c: &char| {
            match c {
                '(' => inside += 1,
                ')' => inside -= 1,
                _ => return inside <= 0,
            }
            false
        };
        words(&name.chars().filter(outside).collect::<String>())
    });
    names.filter(|n| !n.is_empty()).collect()
}

/// The names in what a clip is called, "Ann / Bea" or "Ann and Bea".
fn people(name: &str) -> Vec<Vec<String>> {
    let parts = name.split(['/', '&', '+']);
    let parts = parts.flat_map(|p| p.split(" and "));
    parts.map(words).filter(|p| !p.is_empty()).collect()
}

/// How well a boat's crew fits a name: 3 = it is the whole crew, 2 = one or
/// some of them, 1 = only a part of a name, 0 = not at all. Names of two people
/// are never mixed.
fn fit(crew: &[Vec<String>], name: &[Vec<String>]) -> u8 {
    let has = |all: &[String], some: &[String]| some.iter().all(|w| all.contains(w));
    let same = |a: &[String], b: &[String]| has(a, b) && has(b, a);
    let in_one = |by: &dyn Fn(&[String], &[String]) -> bool| {
        !name.is_empty() && name.iter().all(|n| crew.iter().any(|m| by(m, n)))
    };
    if crew.is_empty() || name.is_empty() {
        0
    } else if in_one(&same) && crew.iter().all(|m| name.iter().any(|n| same(m, n)))
        || name.len() == 1 && same(&crew.concat(), &name[0])
    {
        3
    } else if in_one(&same) {
        2
    } else if in_one(&has)
        || crew
            .iter()
            .any(|m| m.len() > 1 && name.iter().any(|n| has(n, m)))
    {
        1
    } else {
        0
    }
}

/// The lines of the list with this clip's paddler, and how well they fit. None
/// if there is a doubt who is meant.
fn find(list: &List, crews: &[Vec<Vec<String>>], clip: &Mine) -> (Vec<usize>, u8) {
    let name = people(clip.name);
    let mut best = 0;
    let mut found: Vec<usize> = Vec::new();
    for (i, (entry, crew)) in list.entries.iter().zip(crews).enumerate() {
        if entry.boat.is_some_and(|b| b != clip.class) {
            continue;
        }
        let fit = fit(crew, &name);
        if fit > best {
            best = fit;
            found.clear();
        }
        if fit > 0 && fit == best {
            found.push(i);
        }
    }
    let one = |i: &usize| {
        let (a, b) = (&crews[*i], &crews[found[0]]);
        fit(a, b) == 3
    };
    if best < 3 && !found.iter().all(one) || found.len() > MAX_LINES {
        found.clear();
    }
    (found, best)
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

/// What is known of a run besides its time in the list.
struct Line<'l> {
    at: (usize, usize),
    run: &'l Run,
    /// The class of the boat is not sure.
    vague: bool,
}

/// Gives the clips `these`, which are all of the same boat, runs of the lines
/// `boats`. `found` has what other clips have.
fn by_time(
    lines: &[Line],
    clips: &[Mine],
    these: &[usize],
    found: &mut [Option<(usize, usize)>],
    unsure: &mut [bool],
) -> bool {
    let sorted = |mut times: Vec<(usize, f64)>| {
        times.sort_by(|a, b| a.1.total_cmp(&b.1));
        times
    };
    let taken: Vec<(usize, usize)> = found.iter().flatten().copied().collect();
    let mine = these.iter().filter(|i| clips[**i].has.is_none());
    let mine = sorted(
        mine.filter_map(|i| Some((*i, clips[*i].seconds?)))
            .collect(),
    );
    let free = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !taken.contains(&l.at));
    let free = sorted(
        free.filter_map(|(i, l)| Some((i, l.run.seconds?)))
            .collect(),
    );
    for ((clip, _), line) in mine.iter().zip(together(&mine, &free)) {
        found[*clip] = line.map(|l| lines[l].at);
    }
    let time_of = |at| lines.iter().find(|l| l.at == at)?.run.seconds;
    // A second camera of a run that another clip has already.
    for (clip, seconds) in &mine {
        let off = |at: (usize, usize)| Some((time_of(at)? - seconds).powi(2));
        let other = these
            .iter()
            .filter(|i| {
                let close = |t: f64| (t - seconds).abs() <= SAME_RUN;
                clips[**i].has.is_some() && clips[**i].seconds.is_some_and(close)
            })
            .find_map(|i| clips[*i].has);
        if let Some(run) = other
            && let Some(more) = off(run)
            && more.sqrt() <= near(*seconds)
            && found[*clip]
                .and_then(off)
                .is_none_or(|now| more + 1.0 < now)
        {
            found[*clip] = Some(run);
        }
    }
    // Take back what is not sure.
    let given = found.to_vec();
    let mut all_sure = true;
    for (clip, seconds) in &mine {
        let Some(at) = given[*clip] else { continue };
        let Some(time) = time_of(at) else { continue };
        let off = (time - seconds).abs();
        let others = || lines.iter().filter(|l| l.at != at);
        let as_near = others().any(|l| {
            let near = |t: f64| (t - seconds).abs() < 2.0 * off + 0.3;
            !given.contains(&Some(l.at)) && l.run.seconds.is_some_and(near)
        });
        let odd = lines.iter().any(|l| l.at == at && l.run.odd);
        if as_near || odd {
            found[*clip] = None;
            all_sure = false;
        }
        // One without a time in the list can be the one that was filmed.
        unsure[*clip] = others().any(|l| {
            let twin = |t: f64| (t - time).abs() < 0.3;
            l.run.seconds.is_some_and(twin)
                || l.run.seconds.is_none()
                    && l.run.status != OfficialStatus::DidNotStart
                    && off > 0.5
                    && !given.contains(&Some(l.at))
        });
    }
    all_sure
}

/// Gives the other clips the other runs, one after the other, if there are as
/// many of both.
fn in_order(
    lines: &[Line],
    clips: &[Mine],
    these: &[usize],
    found: &mut [Option<(usize, usize)>],
    unsure: &mut [bool],
) {
    let one_boat = lines.iter().all(|l| l.at.0 == lines[0].at.0 && !l.vague);
    let all_there = lines.iter().zip(1..).all(|(l, n)| l.run.number == n);
    let runs: Vec<&Line> = lines
        .iter()
        .filter(|l| l.run.status != OfficialStatus::DidNotStart && !found.contains(&Some(l.at)))
        .collect();
    let left: Vec<usize> = these
        .iter()
        .copied()
        .filter(|i| found[*i].is_none())
        .collect();
    let too_long = |(clip, line): (&usize, &&Line)| {
        let times = clips[*clip].seconds.zip(line.run.seconds);
        times.is_some_and(|(measured, t)| measured > t + near(measured))
    };
    if !one_boat || !all_there || runs.len() != left.len() || left.iter().zip(&runs).any(too_long) {
        return;
    }
    for (clip, line) in left.iter().zip(runs) {
        let ended = line.run.status != OfficialStatus::Finished;
        if !line.run.odd && (ended || line.run.seconds.is_some()) {
            found[*clip] = Some(line.at);
            unsure[*clip] = true;
        }
    }
}

/// Proposes a run of the list for every clip, but only where little speaks
/// against it.
pub fn propose(list: &List, clips: &[Mine]) -> Vec<Option<Offer>> {
    let crews: Vec<_> = list.entries.iter().map(crew).collect();
    let boats: Vec<(Vec<usize>, u8)> = clips.iter().map(|c| find(list, &crews, c)).collect();
    let mut found: Vec<Option<(usize, usize)>> = clips.iter().map(|c| c.has).collect();
    let mut unsure = vec![false; clips.len()];
    let some_told = list.entries.iter().any(|e| e.boat.is_some());
    let vague = |boats: &[usize], i: usize| match list.entries[i].boat {
        Some(BoatClass::K1 | BoatClass::C1) => crews[i].len() > 1,
        Some(_) => false,
        None => some_told || boats.len() > 1,
    };
    for (first, (boat, _)) in boats.iter().enumerate() {
        if boat.is_empty() || boats[..first].iter().any(|(b, _)| b == boat) {
            continue;
        }
        let these: Vec<usize> = (first..clips.len())
            .filter(|i| boats[*i].0 == *boat)
            .collect();
        let lines: Vec<Line> = boat
            .iter()
            .flat_map(|&i| {
                let vague = vague(boat, i);
                let runs = list.entries[i].runs.iter().enumerate();
                runs.map(move |(n, run)| Line {
                    at: (i, n),
                    run,
                    vague,
                })
            })
            .collect();
        if !lines.is_empty() && by_time(&lines, clips, &these, &mut found, &mut unsure) {
            in_order(&lines, clips, &these, &mut found, &mut unsure);
        }
    }
    let offer = |(i, run): (usize, Option<(usize, usize)>)| {
        let (boat, r) = run?;
        let (lines, fit) = &boats[i];
        let of = list.entries.get(boat)?.runs.get(r)?;
        let finished = of.status == OfficialStatus::Finished;
        let doubts = [
            (*fit < 2, Doubt::Name),
            (vague(lines, boat), Doubt::Class),
            (unsure[i], Doubt::Run),
            (
                clips[i].slalom && finished && of.penalty.is_none(),
                Doubt::Penalties,
            ),
        ];
        let doubt = doubts.into_iter().find(|(is, _)| *is).map(|(_, d)| d);
        Some(Offer {
            run: (boat, r),
            doubt: doubt.filter(|_| clips[i].has.is_none()),
        })
    };
    found.into_iter().enumerate().map(offer).collect()
}

/// Looks for the run that the clip of `name` got `result` from.
pub(super) fn kept(list: &List, result: &OfficialResult, name: &str) -> Kept {
    let name = people(name);
    let close = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < 0.005,
        (a, b) => a.is_none() && b.is_none(),
    };
    let same = |e: &Entry, r: &Run| {
        (&e.class, r.number, r.status) == (&result.class, result.run, result.status)
            && close(r.seconds, result.seconds)
    };
    let mut found: Vec<((usize, usize), u8)> = Vec::new();
    if result.event == list.event {
        for (i, e) in list.entries.iter().enumerate() {
            let runs = e.runs.iter().enumerate().filter(|(_, r)| same(e, r));
            found.extend(runs.map(|(n, _)| ((i, n), fit(&crew(e), &name))));
        }
    }
    let best = found.iter().max_by_key(|(_, fit)| *fit).copied();
    match best {
        _ if result.event != list.event => Kept::Elsewhere,
        // A clip that does not say whose it is.
        Some((at, _)) if name.is_empty() && found.len() == 1 => Kept::Here(at),
        Some((at, 1..)) => Kept::Here(at),
        _ if name.is_empty() => Kept::Elsewhere,
        _ => Kept::NotTheirs,
    }
}
