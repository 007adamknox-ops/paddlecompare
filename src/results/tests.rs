//! Results lists made up here, in the shape timing programs give them.

use std::io::Write as _;

use super::pair::Offer;
use super::table::{place_of, time};
use super::*;
use crate::model::BoatClass::{self, C1, K1, Other};

mod lists;

/// Where the headings of the PDF stand, and whether what is under them is
/// centred.
const HEADINGS: [(&str, f64, bool); 14] = [
    ("Pos", 50.0, true),
    ("Name", 185.0, false),
    ("Club", 771.0, false),
    ("Craft", 1474.0, true),
    ("Age", 1640.0, true),
    ("Start 1", 1857.0, true),
    ("Finish 1", 2146.0, true),
    ("Elapsed 1", 2410.0, true),
    ("Start 2", 2722.0, true),
    ("Finish 2", 3010.0, true),
    ("Elapsed 2", 3274.0, true),
    ("Best Run", 3533.0, true),
    ("Diff", 3827.0, true),
    ("Points", 4034.0, true),
];

/// Text as the timing program writes it, with everything but letters and
/// digits as a number.
fn escaped(text: &str) -> String {
    crate::export::pdf::win_ansi(text)
        .iter()
        .map(|b| match b {
            b if b.is_ascii_alphanumeric() => char::from(*b).to_string(),
            b => format!("\\{b:03o}"),
        })
        .collect()
}

fn page_of(rows: &str) -> String {
    let mut out = String::from(
        "0.2 0 0 0.2 0 0 cm\n/F1 50 Tf\nq\n750 0 0 200 30 2576 cm\n/X1 Do\nQ\nBT\n/F1 90 Tf\n0 0 0 rg\n",
    );
    // The date is written before the line above it, as in the real ones.
    out += &format!("1613 2851 Td\n({}) Tj\n", escaped("Weir Cup 2030"));
    out += &format!("64.5 -250 Td\n({}) Tj\n", escaped("Monday 1st April 2030"));
    out += &format!(
        "-88.5 100 Td\n({}) Tj\n",
        escaped("Sprint - Provisional Results")
    );
    out += "/F1 50 Tf\n-1589 -225 Td\n";
    let mut at = 0.0;
    for (text, left, _) in HEADINGS {
        out += &format!("{} 0 Td\n({}) Tj\n", left - at, escaped(text));
        at = left;
    }
    out += "ET\n0 w\n50 2451 m\n4159 2451 l\nS\nBT\n/F1 60 Tf\n50 100 Td\n";
    out += &format!(
        "({}) Tj\n",
        escaped("Created by Zed on 2-4-2030 - Timer 1.0 (2)")
    );
    out += &format!("3822 0 Td\n({}) Tj\nET\n", escaped("Page 1 of 2"));
    let width = |text: &str, size: f64| {
        let bytes = crate::export::pdf::win_ansi(text);
        bytes
            .iter()
            .map(|b| font::Font::default().width(u32::from(*b)))
            .sum::<f64>()
            * size
            / 1000.0
    };
    let mut y = 2399.0;
    for row in rows.lines().map(str::trim).filter(|r| !r.is_empty()) {
        if !row.contains('|') {
            out += &format!(
                "BT\n/F2 60 Tf\n50 {y} Td\n({}) Tj\nET\nBT\nET\n",
                escaped(row)
            );
            y -= 82.5;
            continue;
        }
        out += &format!("BT\n/F1 50 Tf\n0 {y} Td\n");
        let mut at = 0.0;
        for (cell, (heading, left, centred)) in row.split('|').map(str::trim).zip(HEADINGS) {
            let x = if centred {
                left + (width(heading, 50.0) - width(cell, 50.0)) / 2.0
            } else {
                left
            };
            out += &format!("{:.5} 0 Td\n", x - at);
            if !cell.is_empty() {
                out += &format!("({}) Tj\n", escaped(cell));
            }
            out += "/F1 50 Tf\n";
            at = x;
        }
        out += "ET\n";
        y -= 55.0;
    }
    out
}

fn packed(data: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(data).expect("pack");
    z.finish().expect("pack")
}

/// A PDF with these pages, the way the timing program's library writes it.
fn file_of(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.3\n%\xb7\xbe\xad\xaa\n".to_vec();
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", 10 + 3 * i))
        .collect();
    let mut add = |text: String, stream: Option<&[u8]>| {
        out.extend(text.replace(" ;", "\n").as_bytes());
        if let Some(stream) = stream {
            out.extend(b"stream\r\n");
            out.extend(stream);
            out.extend(b"\nendstream");
        }
        out.extend(b"\nendobj\n");
    };
    add("1 0 obj ;<< ;/Type /Catalog ;/Pages 2 0 R ;>>".into(), None);
    add(
        format!(
            "2 0 obj ;<< ;/Type /Pages ;/Kids [ {kids}] ;/Count {} ;>>",
            pages.len()
        ),
        None,
    );
    for (n, font) in [(4, "Times-Roman"), (6, "Times-Bold")] {
        add(
            format!(
                "{n} 0 obj ;<< ;/Type /Font ;/BaseFont /{font} ;/Subtype /Type1 ;/Encoding /WinAnsiEncoding ;>>"
            ),
            None,
        );
    }
    for (i, page) in pages.iter().enumerate() {
        let n = 10 + 3 * i;
        add(
            format!(
                "{n} 0 obj ;<< ;/Type /Page ;/MediaBox [ 0 0 841.89 595.276 ] ;/Contents {} 0 R ;/Resources << ;/ProcSet [ /PDF /Text ] ;/Font << ;/F1 4 0 R ;/F2 6 0 R ;>> ;>> ;/Parent 2 0 R ;>>",
                n + 1
            ),
            None,
        );
        add(
            format!(
                "{} 0 obj ;<< ;/Length {} 0 R ;/Filter [ /FlateDecode ] ;>> ;",
                n + 1,
                n + 2
            ),
            Some(page),
        );
        add(format!("{} 0 obj ;{}", n + 2, page.len()), None);
    }
    out.extend(b"trailer\n<<\n/Root 1 0 R\n/Size 25\n>>\n%%EOF\n");
    out
}

/// A race over two pages, with all that is odd in real lists: crews, runs
/// nobody started or finished, a place given twice, and times that cannot be.
pub fn race_pdf() -> Vec<u8> {
    let first = page_of(
        "WK1
        1|Ann Example|Upper Weir CC||U23|12:16:07.32|12:17:06.54|00:59.22|13:36:07.42|13:37:08.07|01:00.65|00:59.22||2200
        2|Bèa Sämple|Paddelfreunde am Mühlengraben||S|12:01:07.13|12:02:07.82|01:00.69|13:21:07.46|13:22:10.42|01:02.96|01:00.69|00:01.47|2170
        3|Dee Specimen|Pool Club||U18|12:03:07.90|DNF||13:12:23.81|13:27:31.37|15:07.56|15:07.56|14:08.34|1
        |Eve Placeholder|Pool Club||U18|12:09:00|DNS||13:29:00|DNS||||
        MC2
        1|Cal Tester|Lower Weir CC||S|12:58:07.19|12:59:06.50|00:59.31|14:14:06.96|14:15:06.60|00:59.64|00:59.31||2200
        |Gus Tryout|Upper Weir CC||||||||||||",
    );
    let second = page_of(
        "MC2
        6|Hal Dummy|Pool Club||U23|00:13:03.56|DNF||||||||
        |Ian Mockup|||||||||||||
        6|Jon Sketch|Pool Club||V40|12:49:00|DNS||14:09:00|DNS||||
        |Kit Outline|Lower Weir CC||||||||||||
        MxC2
        1|Bèa Sämple|Pool Club||S|13:00:08.14|13:01:19.87|01:11.73|14:23:08.20|14:24:16.50|01:08.30|01:08.30||2200
        |Hal Dummy|Pool Club||||||||||||",
    );
    file_of(&[packed(first.as_bytes()), packed(second.as_bytes())])
}

fn list(data: &[u8]) -> List {
    match read_bytes(data) {
        Ok(list) => list,
        Err(e) => panic!("{e:#}"),
    }
}

fn problem(data: &[u8]) -> String {
    match read_bytes(data) {
        Ok(_) => panic!("was read"),
        Err(e) => format!("{e:#}"),
    }
}

/// "1: 59.22" for every run.
fn runs_of(e: &Entry) -> Vec<String> {
    let run = |r: &Run| {
        let status = match r.status {
            OfficialStatus::Finished => "",
            OfficialStatus::DidNotFinish => " DNF",
            OfficialStatus::DidNotStart => " DNS",
            OfficialStatus::Disqualified => " DSQ",
        };
        let seconds = r.seconds.map_or(String::new(), |s| format!(" {s:.2}"));
        let penalty = r.penalty.map_or(String::new(), |s| format!(" +{s}"));
        format!("{}:{seconds}{penalty}{status}", r.number)
    };
    e.runs.iter().map(run).collect()
}

#[test]
fn a_pdf_is_read_as_it_is() {
    let list = list(&race_pdf());
    assert_eq!(list.event, "Weir Cup 2030");
    let all: Vec<(&str, Option<u32>, String, Vec<String>)> = list
        .entries
        .iter()
        .map(|e| (e.class.as_str(), e.place, e.crew(), runs_of(e)))
        .collect();
    let row = |class, place, crew: &str, runs: &[&str]| {
        let runs = runs.iter().map(|r| (*r).to_owned()).collect();
        (class, place, crew.to_owned(), runs)
    };
    assert_eq!(
        all,
        [
            row("WK1", Some(1), "Ann Example", &["1: 59.22", "2: 60.65"]),
            row("WK1", Some(2), "Bèa Sämple", &["1: 60.69", "2: 62.96"]),
            row("WK1", Some(3), "Dee Specimen", &["1: DNF", "2: 907.56"]),
            row("WK1", None, "Eve Placeholder", &["1: DNS", "2: DNS"]),
            row(
                "MC2",
                Some(1),
                "Cal Tester / Gus Tryout",
                &["1: 59.31", "2: 59.64"]
            ),
            row("MC2", Some(6), "Hal Dummy / Ian Mockup", &["1: DNF"]),
            row(
                "MC2",
                Some(6),
                "Jon Sketch / Kit Outline",
                &["1: DNS", "2: DNS"]
            ),
            row(
                "MxC2",
                Some(1),
                "Bèa Sämple / Hal Dummy",
                &["1: 71.73", "2: 68.30"]
            ),
        ]
    );
    let e = &list.entries;
    assert_eq!(e[1].clubs, ["Paddelfreunde am Mühlengraben"]);
    assert_eq!(e[4].clubs, ["Lower Weir CC", "Upper Weir CC"]);
    assert_eq!((e[0].age.as_str(), e[0].behind), ("U23", None));

    let r = list.result(2, 1).expect("result");
    assert_eq!(r.event, "Weir Cup 2030");
    assert_eq!(
        (r.class.as_str(), r.run, r.seconds),
        ("WK1", 2, Some(907.56))
    );
    assert_eq!(
        (r.place, r.field),
        (Some(3), Some(3)),
        "who did not start does not count"
    );
    assert!(r.behind.is_some_and(|b| (b - 848.34).abs() < 1e-9));
    assert!(list.result(2, 2).is_none() && list.result(99, 0).is_none());
}

#[test]
fn words_written_one_by_one_are_put_together() {
    // As office programs do it: every word, or part of one, on its own.
    let mut page = String::from(
        "BT /F1 10 Tf 40 500 Td [(P) 20 (os)] TJ 30 0 Td (Name) Tj 100 0 Td (Class) Tj 60 0 Td (Run) Tj 18 0 Td (1) Tj ET\n",
    );
    page += "BT /F1 10 Tf 1 0 0 1 40 480 Tm (1) Tj ET BT /F1 10 Tf 70 480 Td [(Ann) -250 (Ex) 15 (ample)] TJ ET\n";
    page += "q 1 0 0 1 170 480 cm BT /F1 10 Tf (K1) ' ET Q BT /F1 10 Tf 230 480 Td <35392e3232> Tj ET\n";
    page += "BI /W 1 /H 1 ID (( \x01 EI BT /F1 10 Tf 12 TL 70 480 Td T* (Bob Sample) Tj ET BT /F1 10 Tf 230 468 Td (DSQ) Tj ET";
    let mut data = file_of(&[packed(page.as_bytes())]);
    let list = self::list(&data);
    let all: Vec<_> = list
        .entries
        .iter()
        .map(|e| (e.crew(), e.class.clone(), runs_of(e)))
        .collect();
    assert_eq!(
        all,
        [
            (
                "Ann Example".into(),
                "K1".into(),
                vec!["1: 59.22".to_owned()]
            ),
            (
                "Bob Sample".into(),
                String::new(),
                vec!["1: DSQ".to_owned()]
            ),
        ]
    );
    // A page added to the end of the file takes the place of the first one.
    let newer = packed(page.replace("Bob", "Rob").as_bytes());
    data.extend(b"\n11 0 obj << /Filter /FlateDecode >> stream\n");
    data.extend(newer);
    data.extend(b"\nendstream endobj");
    assert_eq!(self::list(&data).entries[1].crew(), "Rob Sample");
}

#[test]
fn a_file_that_is_no_list_says_what_it_is() {
    let one = |page: &str| file_of(&[packed(page.as_bytes())]);
    assert!(problem(&one("q 100 0 0 100 0 0 cm /X1 Do Q")).contains("scanned picture"));
    assert!(problem(&one("BT /F1 10 Tf (Dear all, the race is off.) Tj ET")).contains("no table"));
    assert!(problem(&page_only("")).contains("no names"));
    let text = String::from_utf8_lossy(&race_pdf()).into_owned();
    let locked = text.replace("/Size 25", "/Encrypt 9 0 R");
    assert!(problem(locked.as_bytes()).contains("locked"));
    let glyphs = one("BT /F1 10 Tf (abc) Tj ET");
    let glyphs = String::from_utf8_lossy(&glyphs).replace("/Subtype /Type1", "/Subtype /Type0");
    // Changing it as text spoils the packed part, so only the start is used.
    assert!(!problem(glyphs.as_bytes()).is_empty());
    assert!(problem(b"%PDF-1.7\nnothing of use").contains("can't read this PDF"));
    assert!(problem(b"PK\x03\x04 a workbook").contains("save it as CSV"));
    assert!(problem(b"\x89PNG\0\0\0").contains("not a PDF or CSV"));
    assert!(problem(b"").contains("no table"));
    assert!(problem(b"Name,Club\nAnn,Pool\n").contains("no times"));
    assert!(problem(b"Name,Time\n").contains("no names"));
}

fn page_only(rows: &str) -> Vec<u8> {
    file_of(&[packed(page_of(rows).as_bytes())])
}

/// Whatever is in the file, there is an answer, and soon.
#[test]
fn a_damaged_or_hostile_file_does_no_harm() {
    let start = std::time::Instant::now();
    let good = race_pdf();
    let whole = list(&good);
    for end in (0..good.len()).step_by(7) {
        if let Ok(cut) = read_bytes(&good[..end]) {
            assert!(cut == whole, "a part was taken for the whole at {end}");
        }
    }
    let plain = page_of("WK1\n1|Ann Example|Pool Club||S|1|2|00:59.22|3|4|01:00.65|||");
    let mut seed = 7u32;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % below
    };
    for _ in 0..1500 {
        let mut file = good.clone();
        let mut page = plain.clone().into_bytes();
        for _ in 0..8 {
            let (at, to) = (random(file.len()), random(256) as u8);
            file[at] = to;
            let (at, to) = (random(page.len()), b"()<>[]{}/%\\-9 RQETJd'"[random(21)]);
            page[at] = to;
        }
        let _ = read_bytes(&file);
        let _ = read_bytes(&file_of(&[packed(&page)]));
        let _ = read_bytes(&page);
    }

    // Unpacks to a thousand times its size.
    let bomb = packed(&vec![b' '; 200 << 20]);
    assert!(problem(&file_of(&[bomb])).contains("too big"));
    // Pages that lead back to where they are from.
    let round = b"%PDF-1.3\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj 2 0 obj << /Kids [2 0 R 2 0 R] >> endobj";
    assert!(problem(round).contains("damaged"));
    let page = |text: String| file_of(&[packed(text.as_bytes())]);
    let _ = read_bytes(&page("[".repeat(1 << 20)));
    let _ = read_bytes(&page("q ".repeat(1 << 20)));
    let _ = read_bytes(&page("0 ".repeat(4 << 20)));
    let _ = read_bytes(&page(format!("/F1 1e9 Tf {} Tj", "9".repeat(9999))));
    let mut nested = b"%PDF-1.3\n1 0 obj ".to_vec();
    nested.extend("<<[".repeat(1 << 20).bytes());
    let _ = read_bytes(&nested);
    // Everything on one line, or in one cell.
    let words = "(Name) Tj 3 0 Td ".repeat(150_000);
    let _ = read_bytes(&page(format!("BT /F1 1 Tf {words} ET")));
    let _ = read_bytes(",".repeat(20 << 20).as_bytes());
    let _ = read_bytes("Name,Time\n\"".repeat(1 << 20).as_bytes());
    let _ = read_bytes(format!("Name,Time\n{}", "Ann,1\n".repeat(1 << 20)).as_bytes());
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn csv_is_read_as_spreadsheets_save_it() {
    // Excel with a comma for decimals, in Windows-1252.
    let text = b"Winter Slalom;;;;;;\r\n;;;;;;\r\nRank;Name;Club;Run 1 Time;Run 1 Pen;Run 2 Time;Run 2 Pen\r\nK1 Men;;;;;;\r\n1;EXAMPLE Zo\xeb;\"Weir; Upper\";92,30;4;95,1;0\r\n2;\"Cal \"\"CJ\"\" Tester\";Pool;1:35.02;;DNF;\r\n;Dan Sample;Pool;DNS;;;\r\n";
    let list = self::list(text);
    assert_eq!(list.event, "Winter Slalom");
    let e = &list.entries;
    assert_eq!(
        (
            e[0].crew().as_str(),
            e[0].class.as_str(),
            e[0].clubs[0].as_str()
        ),
        ("EXAMPLE Zoë", "K1 Men", "Weir; Upper")
    );
    assert_eq!(runs_of(&e[0]), ["1: 92.30 +4", "2: 95.10 +0"]);
    assert_eq!(e[1].crew(), "Cal \"CJ\" Tester");
    assert_eq!(runs_of(&e[1]), ["1: 95.02", "2: DNF"]);
    assert_eq!(runs_of(&e[2]), ["1: DNS"]);

    // A table for every class, each with the headings again.
    let each = "Pool Race\nMK1,,\nPos,Name,Time\n1,Cal Tester,59.22\nWK1,,\nPos,Name,Time\n1,Ann Example,61\n";
    let list = self::list(each.as_bytes());
    assert_eq!(list.event, "Pool Race");
    let all: Vec<_> = list
        .entries
        .iter()
        .map(|e| (e.crew(), e.class.as_str()))
        .collect();
    assert_eq!(
        all,
        [("Cal Tester".into(), "MK1"), ("Ann Example".into(), "WK1")]
    );

    // One run, with first and last names, and the time only with penalties.
    let one = "\u{feff}Position,First name,Last name,Category,Penalties,Total,Behind\n1.,Ann,Example,WK1,2,60.50,\n=2,Bea,Sample,WK1,,61.00,+0.50\nDSQ,Dee,Specimen,WK1,,,\n";
    let list = self::list(one.as_bytes());
    let e = &list.entries;
    assert_eq!(
        (e[0].crew().as_str(), e[0].class.as_str()),
        ("Ann Example", "WK1")
    );
    assert_eq!(runs_of(&e[0]), ["1: 58.50 +2"]);
    assert_eq!((e[1].place, e[1].behind), (Some(2), Some(0.5)));
    assert_eq!(runs_of(&e[2]), ["1: DSQ"]);

    // Tabs, headings that come twice, and both of a crew in one cell.
    let twice =
        "Name\tTime\tPenalty\tTime\tPenalty\tBest\nAnn Example / Bea Sample\t60\t2\t61\t0\t61\n";
    let list = self::list(twice.as_bytes());
    assert_eq!(list.entries[0].names, ["Ann Example", "Bea Sample"]);
    assert_eq!(runs_of(&list.entries[0]), ["1: 60.00 +2", "2: 61.00 +0"]);
}

#[test]
fn times_and_places_are_read_the_way_they_are_written() {
    for (text, seconds) in [
        ("59.22", Some(59.22)),
        ("00:59.22", Some(59.22)),
        ("1:02:03.4", Some(3723.4)),
        ("59,22 s", Some(59.22)),
        ("15:07.56", Some(907.56)),
        ("", None),
        ("DNF", None),
        ("1.2.3", None),
        ("1:2:3:4", None),
        ("-3", None),
        ("1.5:20", None),
        ("1'43.74", Some(103.74)),
    ] {
        assert_eq!(time(text), seconds, "{text}");
    }
    assert_eq!(
        [place_of("3."), place_of("=3"), place_of("0"), place_of("-")],
        [Some(3), Some(3), None, None]
    );
}

/// What `list` proposes for clips of `(name, class, measured time)`.
fn offers(list: &List, clips: &[(&str, BoatClass, Option<f64>)]) -> Vec<Option<Offer>> {
    let mine: Vec<Mine> = clips
        .iter()
        .map(|&(name, class, seconds)| mine(name, class, seconds, None))
        .collect();
    propose(list, &mine)
}

fn mine(
    name: &str,
    class: BoatClass,
    seconds: Option<f64>,
    has: Option<(usize, usize)>,
) -> Mine<'_> {
    Mine {
        name,
        class,
        seconds,
        slalom: false,
        has,
    }
}

fn sure(boat: usize, run: usize) -> Option<Offer> {
    Some(Offer {
        run: (boat, run),
        doubt: None,
    })
}

fn check(boat: usize, run: usize, doubt: Doubt) -> Option<Offer> {
    Some(Offer {
        run: (boat, run),
        doubt: Some(doubt),
    })
}

#[test]
fn every_clip_is_offered_the_run_it_shows() {
    let list = list(&race_pdf());
    let clips = |all: &[(&str, BoatClass, Option<f64>)]| offers(&list, all);
    // Accents, capitals and the order of the names do not matter. The nearest
    // time tells the run, whatever the order of the clips.
    assert_eq!(
        clips(&[
            ("Ann Example", K1, Some(60.5)),
            ("example ANN", K1, Some(59.3)),
            ("SAMPLE, Bea", K1, Some(60.7)),
        ]),
        [sure(0, 1), sure(0, 0), sure(1, 0)]
    );
    // Both are nearest to the second run, but only one of them can be it.
    let ann = |a, b| clips(&[("Ann Example", K1, Some(a)), ("Ann Example", K1, Some(b))]);
    let [first, second] = [0, 1].map(|run| list.entries[0].runs[run].seconds.expect("time"));
    let (slow, fast) = (first.max(second), first.min(second));
    let (slower, faster) = (usize::from(second > first), usize::from(second < first));
    let part = slow - fast + 0.3;
    assert!(part < 3.0, "{part}");
    assert_eq!(
        ann(slow - part, fast - part),
        [sure(0, slower), sure(0, faster)]
    );
    // Two cameras saw the same run.
    assert_eq!(ann(fast, fast + 0.1), [sure(0, faster); 2]);
    // The class counts, and one name of a crew is enough.
    assert_eq!(
        clips(&[
            ("Bea Sample", Other, Some(68.2)),
            ("Bea Sample", C1, Some(60.7)),
            ("Hal Dummy", Other, Some(68.2)), // in two boats
            ("Dee Specimen - Run 2", K1, Some(900.0)),
        ]),
        [sure(7, 1), None, None, check(2, 1, Doubt::Name)]
    );
    // Nobody is offered a run that never began, or somebody else's.
    assert_eq!(
        clips(&[
            ("Eve Placeholder", K1, None),
            ("Zed", K1, Some(59.2)),
            ("", K1, Some(59.2))
        ]),
        [None, None, None]
    );
}

#[test]
fn a_run_that_is_only_likely_comes_with_a_remark() {
    let list = list(&race_pdf());
    let ann = |times: &[Option<f64>]| {
        let clips: Vec<_> = times.iter().map(|t| ("Ann Example", K1, *t)).collect();
        offers(&list, &clips)
    };
    // Without times, or only for a part of the course, the clips are in order
    // if there are as many as runs.
    let in_order = [check(0, 0, Doubt::Run), check(0, 1, Doubt::Run)];
    assert_eq!(ann(&[Some(8.4), None]), in_order);
    assert_eq!(
        ann(&[None, Some(60.6)]),
        [check(0, 0, Doubt::Run), sure(0, 1)]
    );
    // Else there is no telling which one is missing.
    assert_eq!(ann(&[None]), [None]);
    assert_eq!(ann(&[None, None, None]), [None; 3]);
    assert_eq!(ann(&[Some(95.0), None]), [None; 2], "longer than any run");
    // In the middle between both runs it can be either.
    assert_eq!(ann(&[Some(59.9)]), [None]);
    // A first name, and another part of a crew.
    assert_eq!(
        offers(&list, &[("Cal", Other, Some(59.45))]),
        [None],
        "0.33 s between the runs"
    );
    assert_eq!(
        offers(
            &list,
            &[("Cal", Other, Some(59.31)), ("Gus", Other, Some(59.6))]
        ),
        [check(4, 0, Doubt::Name), check(4, 1, Doubt::Name)]
    );
    // Slalom without a word about penalties.
    let slalom = Mine {
        slalom: true,
        ..mine("Ann Example", K1, Some(59.2), None)
    };
    assert_eq!(propose(&list, &[slalom]), [check(0, 0, Doubt::Penalties)]);
}

#[test]
fn the_time_tells_which_line_of_a_paddler_it_is() {
    // Heats and final, or one line for each class without its name.
    let list = self::list(
        b"K1 Heat,,\nPos,Name,Time\n1,Ann Example,95.10\n2,Bea Sample,96\nK1 Final,,\n1,Ann Example,91.40\n2,Bea Sample,DNF\n",
    );
    let clips = [
        ("Ann Example", K1, Some(91.5)),
        ("Bea Sample", K1, Some(96.1)),
    ];
    assert_eq!(offers(&list, &clips), [sure(2, 0), sure(1, 0)]);
    let clips = [("Ann Example", K1, None), ("Ann Example", K1, None)];
    assert_eq!(
        offers(&list, &clips),
        [None; 2],
        "it is not known which is which"
    );
    let unnamed = self::list(b"Name,Time\nAnn Example,95.10\nAnn Example,121.40\n");
    let clips = [("Ann Example", K1, Some(121.3))];
    assert_eq!(offers(&unnamed, &clips), [check(1, 0, Doubt::Class)]);
    // The filmed run may be the one without a time.
    let list = self::list(b"Name,Class,Time 1,Time 2\nAnn Example,K1,95.10,DSQ\n");
    let near = |t| offers(&list, &[("Ann Example", K1, Some(t))])[0];
    assert_eq!(
        (near(95.2), near(97.0)),
        (sure(0, 0), check(0, 0, Doubt::Run))
    );
}

#[test]
fn names_of_two_people_are_not_mixed() {
    let list = self::list(
        b"Name,Class,Time\nAnn Example / Bea Sample,C2,95.10\nCal Tester (GBR),K1,80.00\nAnn Tester,K1,70\nAnn Sample,K1,60\nDan Example / Eve Sample / Cal Dummy,K1 Team,120\n",
    );
    let one = |name, class, t| offers(&list, &[(name, class, Some(t))])[0];
    assert_eq!(one("Ann Sample", Other, 95.1), None);
    assert_eq!(one("Bea Sample and Ann Example", Other, 95.1), sure(0, 0));
    assert_eq!(one("Ann Example Bea Sample", Other, 95.1), sure(0, 0));
    assert_eq!(one("Cal Tester", K1, 80.0), sure(1, 0));
    assert_eq!(one("Ann", K1, 70.0), None, "there are two");
    assert_eq!(
        one("Cal Dummy", K1, 120.0),
        check(4, 0, Doubt::Class),
        "a team"
    );
}

#[test]
fn a_time_stays_with_its_paddler() {
    let list = list(&race_pdf());
    // What a clip has already is no other clip's.
    let had = list.result(0, 1).expect("result");
    assert_eq!(list.find(&had, "Ann Example"), Kept::Here((0, 1)));
    let has = Some((0, 1));
    let clips = [
        mine("Ann Example", K1, None, None),
        mine("Ann Example", K1, Some(60.6), has),
        // A second camera.
        mine("Ann Example", K1, Some(60.7), None),
    ];
    assert_eq!(
        propose(&list, &clips[..2]),
        [check(0, 0, Doubt::Run), sure(0, 1)]
    );
    assert_eq!(propose(&list, &clips[1..]), [sure(0, 1); 2]);
    // Two who did not finish are told apart by their names.
    let dnf = self::list(b"Name,Class,Time\nAnn Example,K1,DNF\nBea Sample,K1,DNF\n");
    let had = dnf.result(1, 0).expect("result");
    assert_eq!(dnf.find(&had, "Bea Sample"), Kept::Here((1, 0)));
    assert_eq!(dnf.find(&had, "Cal Tester"), Kept::NotTheirs);
    assert_eq!(dnf.find(&had, ""), Kept::Elsewhere, "it is not known whose");
    let elsewhere = OfficialResult {
        event: "Another race".into(),
        ..had
    };
    assert_eq!(dnf.find(&elsewhere, "Bea Sample"), Kept::Elsewhere);
}
