//! The kinds of lists that are published, each with a made-up one of its shape.

use super::*;

/// A page with these texts, each `(left, height, text)`.
fn placed(texts: &[(f64, f64, &str)]) -> Vec<u8> {
    let mut page = String::from("BT /F1 10 Tf\n");
    for (x, y, text) in texts {
        page += &format!("1 0 0 1 {x} {y} Tm ({}) Tj\n", escaped(text));
    }
    packed((page + "ET").as_bytes())
}

/// A page with rows 20 below each other. A row without "|" is a line of its
/// own, the others have their cells at `columns`.
fn table(columns: &[f64], rows: &str) -> Vec<u8> {
    let rows = rows.lines().map(str::trim).filter(|r| !r.is_empty());
    let mut texts = Vec::new();
    for (row, y) in rows.zip((0..).map(|i| 800.0 - 20.0 * f64::from(i))) {
        if row.contains('|') {
            let cells = row.split('|').map(str::trim).zip(columns);
            texts.extend(
                cells
                    .filter(|(t, _)| !t.is_empty())
                    .map(|(t, x)| (*x, y, t)),
            );
        } else {
            texts.push((30.0, y, row));
        }
    }
    placed(&texts)
}

/// Class, crew and runs of every boat.
fn all(list: &List) -> Vec<String> {
    let entries = list.entries.iter();
    entries
        .map(|e| format!("{} | {} | {}", e.class, e.crew(), runs_of(e).join(", ")))
        .collect()
}

#[test]
fn a_class_goes_on_over_the_page() {
    let columns = [40.0, 80.0, 200.0, 300.0];
    let file = file_of(&[
        table(
            &columns,
            "Weir Cup
            WK1
            Pos|Name|Club|Time
            1|Ann Example|Pool Club|61.00",
        ),
        table(
            &columns,
            "Weir Cup
            2|Bea Sample|Pool Club|62.00
            MK1
            Pos|Name|Club|Time
            1|Cal Tester|Pool Club|59.00",
        ),
        table(
            &columns,
            "Weir Cup
            MC1
            Pos|Name|Club|Time
            1|Dan Specimen|Pool Club|65.00",
        ),
    ]);
    let list = list(&file);
    assert_eq!(list.event, "Weir Cup");
    assert_eq!(
        all(&list),
        [
            "WK1 | Ann Example | 1: 61.00",
            "WK1 | Bea Sample | 1: 62.00",
            "MK1 | Cal Tester | 1: 59.00",
            "MC1 | Dan Specimen | 1: 65.00",
        ]
    );
    assert_eq!(list.entries[1].ranked, Some((2, 2)));
}

#[test]
fn only_a_class_becomes_the_class() {
    // The second line of a long club, a footer, and a paddler without a time.
    let list = list(
        b"Weir Cup\nK1 Men,,,\nPos,Name,Club,Time\n1,Ann Example,Upper Weir,61.00\n,,Paddlers,\n2,Bea Sample,Pool Club,62.00\nPrinted by Zed,,,\n3,Cal Tester,Pool Club,63.00\n,Eve Mockup,,\n4,Dan Specimen,Pool Club,64.00\n",
    );
    for e in &list.entries {
        assert!(["K1 Men", ""].contains(&&*e.class), "{}", e.class);
    }
    assert_eq!(list.entries[1].class, "K1 Men");
    // Classes the app does not know: no class, and nobody in another boat.
    let list = self::list(
        b"K1 Men,,\nPos,Name,Club,Time\n1,Ann Example,Pool,61.00\nZed Memorial Trophy,,,\n,Bea Sample,Pool,\n1,Cal Tester,Pool,63.00\n",
    );
    assert_eq!(
        all(&list),
        [
            "K1 Men | Ann Example | 1: 61.00",
            " | Bea Sample | ",
            " | Cal Tester | 1: 63.00"
        ]
    );
}

#[test]
fn every_table_has_its_own_headings() {
    let list = list(
        b"K1 Men\nPos,Name,Club,Time\n1,Ann Example,Pool,61.00\nK1 Women\nPos,Bib,Name,Time,Pen,Total\n1,7,Bea Sample,62.00,2,64.00\n",
    );
    assert_eq!(
        all(&list),
        [
            "K1 Men | Ann Example | 1: 61.00",
            "K1 Women | Bea Sample | 1: 62.00 +2"
        ]
    );
}

#[test]
fn only_the_time_of_a_run_is_one() {
    let runs = |text: &str| runs_of(&self::list(text.as_bytes()).entries[0]);
    let split = "Name,Split Time,Finish Time\nAnn Example,30.10,61.00\n";
    assert_eq!(runs(split), ["1: 61.00"]);
    for best in ["Best", "Fastest Time", "Combined Time", "Overall Time"] {
        let text = format!("Name,Time 1,Time 2,{best}\nAnn Example,61.00,60.00,60.00\n");
        assert_eq!(runs(&text), ["1: 61.00", "2: 60.00"], "{best}");
    }
    // Words and numbers that stand where there is no time.
    for (cell, run) in [
        ("0.00", "1:"),
        ("999.0", "1:"),
        ("\"999,99\"", "1:"),
        ("99:99:99", "1:"),
        ("NC", "1:"),
        ("RAL", "1:"),
        ("OTL", "1:"),
        ("RET", "1: DNF"),
        ("Capsize", "1: DNF"),
        ("CAP", "1: DNF"),
        ("DSQ-R", "1: DSQ"),
        ("DQB", "1: DSQ"),
        ("dns", "1: DNS"),
    ] {
        assert_eq!(
            runs(&format!("Name,Time\nAnn Example,{cell}\n")),
            [run],
            "{cell}"
        );
    }
}

#[test]
fn the_class_and_the_place_in_it_are_the_right_ones() {
    let list = list(
        b"Division,Class,Pos,Name,Run 1,Run 2\nDiv 1,K1M,1,Ann Example,61.00,62.00\nDiv 1,C1W,2,Bea Sample,63.00,DNF\nDiv 2,K1M,3,Cal Tester,64.00,65.00\nDiv 2,K1M,DNF,Dan Specimen,66.00,\n",
    );
    let e = &list.entries;
    assert_eq!(e[0].class, "K1M");
    assert_eq!((e[1].class.as_str(), e[1].boat), ("C1W", Some(C1)));
    // One order for everybody.
    assert!(e.iter().all(|e| e.ranked.is_none()));
    let r = list.result(1, 0).expect("result");
    assert_eq!((r.place, r.field, r.behind), (None, None, None));
    assert_eq!(runs_of(&e[3]), ["1: 66.00"], "one of the two has a time");
    // A place in the class beside it counts more.
    let both = self::list(
        b"Pos,Class Pos,Class,Name,Time\n1,1,K1M,Ann Example,61.00\n2,1,C1W,Bea Sample,63.00\n3,2,K1M,Cal Tester,64.00\n",
    );
    let ranked: Vec<_> = both.entries.iter().filter_map(|e| e.ranked).collect();
    assert_eq!(ranked, [(1, 2), (1, 1), (2, 2)]);
}

#[test]
fn the_boat_is_told_by_the_class_and_not_by_a_name() {
    use classes::{boat, line, seats};
    for (text, is) in [
        ("MK1", Some(K1)),
        ("K 1 Women U18", Some(K1)),
        ("Men's Kayak", Some(K1)),
        ("Women's Canoe", Some(C1)),
        ("DIV 1 C1W", Some(C1)),
        ("1K1M-27", Some(K1)),
        ("WC2", Some(Other)),
        ("Kayak Cross", Some(BoatClass::KayakCross)),
        ("KX1", Some(BoatClass::KayakCross)),
        ("Weirpark Classic 2030", None),
        ("Heck 1", None),
        ("K 10 Trophy", None),
    ] {
        assert_eq!(boat(text), is, "{text}");
    }
    assert_eq!(line("K1 MEN DIV 2"), Some(classes::Line::Class));
    assert_eq!(line("Final"), Some(classes::Line::Part));
    assert_eq!(line("Ann Example"), None);
    assert_eq!(line("K1 Ann Example"), None);
    assert_eq!(
        [seats("K1M"), seats("C2 Mixed"), seats("K1 Men Team")],
        [1, 2, 3]
    );
}

#[test]
fn unicode_text_of_a_spreadsheet_is_read() {
    let text = "Name\tClass\tTime\nAnn Exämple\tK1\t61,00\n";
    for (mark, big) in [([0xff, 0xfe], false), ([0xfe, 0xff], true)] {
        let mut file = mark.to_vec();
        for unit in text.encode_utf16() {
            file.extend(if big {
                unit.to_be_bytes()
            } else {
                unit.to_le_bytes()
            });
        }
        assert_eq!(all(&list(&file)), ["K1 | Ann Exämple | 1: 61.00"]);
    }
}

/// `file` with its font F1 as `font` says, and the map of its signs.
fn with_font(mut file: Vec<u8>, font: &str, map: &str) -> Vec<u8> {
    file.extend(format!("\n4 0 obj << /Type /Font {font} >> endobj\n90 0 obj << /Filter /FlateDecode >> stream\n").bytes());
    file.extend(packed(map.as_bytes()));
    file.extend(b"\nendstream endobj\n");
    file
}

/// A list in a font whose codes are only numbers of its signs, each `bytes`
/// long, and what says which signs those are.
fn numbered_signs(bytes: usize) -> (Vec<u8>, String) {
    let mut signs: Vec<char> = Vec::new();
    let mut page = String::from("BT /F1 10 Tf\n");
    for (y, row) in [
        (700, ["Name", "Class", "Time"]),
        (680, ["Zoë Example", "K1", "59.22"]),
    ] {
        for (x, text) in [40, 200, 300].into_iter().zip(row) {
            let code = |c: char| {
                let at = signs.iter().position(|s| *s == c).unwrap_or_else(|| {
                    signs.push(c);
                    signs.len() - 1
                });
                format!("{:0w$X}", at + 1, w = bytes * 2)
            };
            let codes: String = text.chars().map(code).collect();
            page += &format!("1 0 0 1 {x} {y} Tm <{codes}> Tj\n");
        }
    }
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin 1 beginbfrange\n<01> <01> <004E>\nendbfrange 99 beginbfchar\n",
    );
    for (i, sign) in signs.iter().enumerate().skip(1) {
        map += &format!(
            "<{:0w$X}> <{:04X}>\n",
            i + 1,
            u32::from(*sign),
            w = bytes * 2
        );
    }
    (
        file_of(&[packed((page + "ET").as_bytes())]),
        map + "endbfchar end",
    )
}

#[test]
fn a_pdf_of_an_office_program_is_read() {
    // LibreOffice: one byte a sign, numbered as they come.
    let (file, map) = numbered_signs(1);
    let widths = "500 ".repeat(40);
    let simple = format!("/Subtype /TrueType /FirstChar 0 /Widths [{widths}] /ToUnicode 90 0 R");
    assert_eq!(
        all(&list(&with_font(file.clone(), &simple, &map))),
        ["K1 | Zoë Example | 1: 59.22"]
    );
    // Without the map nobody knows what it says.
    let unknown = simple.replace("ToUnicode", "Nothing");
    assert!(problem(&with_font(file, &unknown, &map)).contains("can't read"));
    // Others: two bytes a sign, and the widths in another font below.
    let (file, map) = numbered_signs(2);
    let wide = "/Subtype /Type0 /Encoding /Identity-H /ToUnicode 90 0 R /DescendantFonts [<< /DW 500 /W [1 [500 500] 3 9 500] >>]";
    assert_eq!(
        all(&list(&with_font(file.clone(), wide, &map))),
        ["K1 | Zoë Example | 1: 59.22"]
    );
    let unknown = wide.replace("ToUnicode", "Nothing");
    assert!(problem(&with_font(file, &unknown, &map)).contains("can't read"));
}

#[test]
fn accents_with_numbers_of_their_own_are_read() {
    let page = "BT /F1 10 Tf 40 700 Td (Name) Tj 200 0 Td (Time) Tj -200 -20 Td (Zo\\001 M\\002ller) Tj 200 0 Td (59.22) Tj ET";
    let file = || file_of(&[packed(page.as_bytes())]);
    let names = "/Subtype /Type1 /Encoding << /Differences [1 /edieresis /uni00FC] >>";
    assert_eq!(
        list(&with_font(file(), names, "")).entries[0].crew(),
        "Zoë Müller"
    );
    let mac = page.replace("\\001", "\\221").replace("\\002", "\\237");
    let file = file_of(&[packed(mac.as_bytes())]);
    let mac = "/Subtype /TrueType /Encoding /MacRomanEncoding";
    assert_eq!(
        list(&with_font(file, mac, "")).entries[0].crew(),
        "Zoë Müller"
    );
}

#[test]
fn many_pages_with_many_large_fonts_are_no_trouble() {
    let start = std::time::Instant::now();
    let mut file =
        b"%PDF-1.3\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n3 0 obj << /Font << "
            .to_vec();
    for font in 0..1000 {
        file.extend(format!("/F{font} 4 0 R ").bytes());
    }
    file.extend(b">> >> endobj\n4 0 obj << /Type /Font ");
    for i in 0..200_000 {
        file.extend(format!("/X{i} 1 ").bytes());
    }
    file.extend(b">> endobj\n2 0 obj << /Resources 3 0 R /Kids [ ");
    for page in 0..300 {
        file.extend(format!("{} 0 R ", 10 + page).bytes());
    }
    file.extend(b"] >> endobj\n");
    for page in 0..300 {
        file.extend(format!("{} 0 obj << /Type /Page >> endobj\n", 10 + page).bytes());
    }
    assert!(problem(&file).contains("no text"));
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn headings_belong_to_one_table_only() {
    // The row in the middle fits the one above and the one below.
    let texts = [
        (40.0, 715.0, "Name"),
        (200.0, 700.0, "Time"),
        (40.0, 685.0, "Name"),
        (40.0, 660.0, "Ann Example"),
        (200.0, 660.0, "59.22"),
    ];
    let _ = read_bytes(&file_of(&[placed(&texts)]));
}

/// The headings of a British ranking slalom on three lines, and where the cells
/// of a row stand.
const BRITISH: [(&str, &str, f64); 14] = [
    ("", "Pos", 30.0),
    ("", "Bib", 60.0),
    ("", "Name", 90.0),
    ("", "Cat", 210.0),
    ("", "Club", 240.0),
    ("", "Cls", 340.0),
    ("Run1", "Time", 380.0),
    ("Run1", "Pen", 415.0),
    ("Run1", "Total", 445.0),
    ("Run2", "Time", 480.0),
    ("Run2", "Pen", 515.0),
    ("Run2", "Total", 545.0),
    ("", "Best", 580.0),
    ("", "Points", 615.0),
];

fn british(tables: &[(&str, &[&str])]) -> Vec<u8> {
    let mut texts = vec![(300.0, 780.0, "Weir Park Div 1/2 Slalom - 3 May 2030")];
    let mut y = 750.0;
    for (class, rows) in tables {
        texts.push((30.0, y, *class));
        y -= 22.0;
        for (above, heading, x) in BRITISH {
            if above.is_empty() {
                texts.push((x, y, heading));
            } else {
                texts.extend([(x, y + 6.0, above), (x, y - 6.0, heading)]);
            }
        }
        for row in *rows {
            y -= 26.0;
            for (cell, (.., x)) in row.split('|').map(str::trim).zip(BRITISH) {
                // The second line of a cell, and the first one above.
                match cell.split_once('\n') {
                    Some((a, b)) => texts.extend([(x, y + 6.0, a.trim()), (x, y - 6.0, b.trim())]),
                    None if cell.is_empty() => {}
                    None => texts.push((x, y, cell)),
                }
            }
        }
        y -= 30.0;
    }
    texts.push((30.0, 20.0, "Results by Zed 26.1"));
    file_of(&[placed(&texts)])
}

#[test]
fn a_british_slalom_is_read() {
    let list = list(&british(&[
        (
            "K1 MEN DIV 2",
            &[
                "1|41|Ann Example|J14|Pool Club||103.8|2|105.8|98.45|4|102.45|102.45|375",
                "2|42|Bea Sample|S|Upper Weir||110|0|110|DNF|||110|370",
                "3|43|Cal Tester|V|Upper Weir|1K1M-27|999.0|0|999.0|120.1|2|122.1|122.1|",
                "|44|Dan Specimen|U23|Pool Club||DNS|||||||",
            ],
        ),
        (
            "DIV 1 C1W",
            &["1|7|Eve Mockup|J16|Pool Club||130.25|52|182.25|||DSQ-R|182.25|P"],
        ),
        (
            "K1 MEN VETERAN",
            &["1|8|Cal Tester|V|Upper Weir|1K1M-27|121|0|121|120.1|2|122.1|121|"],
        ),
        (
            "C2 DIV P/3",
            &[
                "1|9|Ann Example\nBea Sample|S|Pool Club\nUpper Weir|C2|140|2|142|150|0|150|142|",
                "2|10|Cal Tester / Dan Specimen|S|Pool Club|C2|150|2|152|160|0|160|152|",
            ],
        ),
    ]));
    assert_eq!(list.event, "Weir Park Div 1/2 Slalom - 3 May 2030");
    assert_eq!(
        all(&list),
        [
            "K1 MEN DIV 2 | Ann Example | 1: 103.80 +2, 2: 98.45 +4",
            "K1 MEN DIV 2 | Bea Sample | 1: 110.00 +0, 2: DNF",
            "K1 MEN DIV 2 | Cal Tester | 1: +0, 2: 120.10 +2",
            "K1 MEN DIV 2 | Dan Specimen | 1: DNS",
            "DIV 1 C1W | Eve Mockup | 1: 130.25 +52, 2: DSQ",
            "K1 MEN VETERAN | Cal Tester | 1: 121.00 +0, 2: 120.10 +2",
            "C2 DIV P/3 | Ann Example / Bea Sample | 1: 140.00 +2, 2: 150.00 +0",
            "C2 DIV P/3 | Cal Tester / Dan Specimen | 1: 150.00 +2, 2: 160.00 +0",
        ]
    );
    let e = &list.entries;
    assert_eq!((e[0].age.as_str(), e[0].ranked), ("J14", Some((1, 3))));
    assert_eq!(e[4].boat, Some(C1));
    assert_eq!(e[6].clubs, ["Pool Club", "Upper Weir"]);
    // The time without penalties is what a clip measured from line to line has.
    let clip = Mine {
        slalom: true,
        ..mine("Ann Example", K1, Some(98.5), None)
    };
    assert_eq!(propose(&list, &[clip]), [sure(0, 1)]);
    let r = list.result(0, 1).expect("result");
    assert_eq!((r.seconds, r.penalty_seconds), (Some(98.45), Some(4.0)));
    assert_eq!(
        (r.class.as_str(), r.place, r.field),
        ("K1 MEN DIV 2", Some(1), Some(3))
    );
}

#[test]
fn a_number_written_in_parts_stays_one() {
    // LibreOffice moves some digits a little nearer, and a heading can begin
    // right there. Names can begin before the heading over them.
    let head = "BT /F1 10 Tf 1 0 0 1 100 700 Tm (Name) Tj 1 0 0 1 200 700 Tm (Class) Tj 1 0 0 1 300 700 Tm (Time 1) Tj 1 0 0 1 350 700 Tm (Time 2) Tj\n";
    let row = "1 0 0 1 80.3 680 Tm (Ann) Tj 1 0 0 1 100.1 680 Tm (Example) Tj 1 0 0 1 200 680 Tm (K1) Tj 1 0 0 1 300 680 Tm (99.10) Tj 1 0 0 1 345.05 680 Tm [(9) 5 (8.45)] TJ\n";
    let file = file_of(&[packed(format!("{head}{row}ET").as_bytes())]);
    assert_eq!(all(&list(&file)), ["K1 | Ann Example | 1: 99.10, 2: 98.45"]);
}

#[test]
fn a_british_slalom_as_csv_is_read() {
    let rows = "1,41,Ann Example,J14,Pool Club,,103.8,2,105.8,98.45,4,102.45,102.45,375\n2,42,Bea Sample,S,Upper Weir,1K1M-27,110,0,110,DSQ-R,,,110,NR\n";
    let wanted = [
        "K1 MEN DIV 1 | Ann Example | 1: 103.80 +2, 2: 98.45 +4",
        "K1 MEN DIV 1 | Bea Sample | 1: 110.00 +0, 2: DSQ",
        "C1 WOMEN DIV 1 | Cal Tester | 1: 120.00 +0, 2: 119.00 +2",
    ];
    let other = "C1 WOMEN DIV 1\nHEAD1,7,Cal Tester,S,Pool Club,,120,0,120,119,2,121,120,300\n";
    // All headings, or only the first; the class ends at the next class line.
    for head in [
        "Pos,Bib,Name,Cat,Club,Cls,Run 1 Time,Run 1 Pens,Run 1 Total,Run 2 Time,Run 2 Pens,Run 2 Total,Best,Points\n",
        "Pos\n",
    ] {
        let text = format!("K1 MEN DIV 1\n{head}{rows}{}", other.replace("HEAD", head));
        let list = list(text.as_bytes());
        assert_eq!(all(&list), wanted, "{head}");
        assert_eq!(list.entries[1].age, "S");
    }
    // Without the column for the paddler's own division.
    let text = "K1 MEN DIV 1\nPos\n1,41,Ann Example,J14,Pool Club,103.8,2,105.8,98.45,4,102.45,102.45,375\n";
    assert_eq!(all(&list(text.as_bytes())), wanted[..1]);
    // "Run 1" over its three columns.
    let text = "K1 MEN DIV 1\n,,,Run 1,,,Run 2,,,\nPos,Bib,Name,Time,Pens,Total,Time,Pens,Total,Best\n1,41,Ann Example,103.8,2,105.8,98.45,4,102.45,102.45\n";
    assert_eq!(all(&list(text.as_bytes())), wanted[..1]);
}

#[test]
fn a_list_that_does_not_add_up_is_not_trusted() {
    // The penalties are in the "time", and the "total" is without them.
    let swapped =
        "Name,Class,Time,Pen,Total\nAnn Example,K1,102.45,4,98.45\nBea Sample,K1,112,2,110\n";
    assert_eq!(
        all(&list(swapped.as_bytes())),
        [
            "K1 | Ann Example | 1: 98.45 +4",
            "K1 | Bea Sample | 1: 110.00 +2"
        ]
    );
    let nonsense =
        "Name,Class,Time,Pen,Total\nAnn Example,K1,102.45,4,98\nBea Sample,K1,112,2,250\n";
    assert!(problem(nonsense.as_bytes()).contains("do not add up"));
    let unclear = "Name,Class,Time,Pen\nAnn Example,K1,98.45,2+2\n";
    let clip = [("Ann Example", K1, Some(98.5))];
    assert_eq!(offers(&list(unclear.as_bytes()), &clip), [None]);
    // One row that is wrong is only not proposed.
    let one = "Name,Class,Time,Pen,Total\nAnn Example,K1,98.45,4,192.45\nBea Sample,K1,112,2,114\nCal Tester,K1,100,2,102\n";
    let list = list(one.as_bytes());
    let clips = [
        ("Ann Example", K1, Some(98.5)),
        ("Bea Sample", K1, Some(112.1)),
    ];
    assert_eq!(offers(&list, &clips), [None, sure(1, 0)]);
}

/// Texts of a table whose headings stand on three lines: `"Pen. Sec."` is put
/// under each other at its space.
fn canoe123(headings: &[(&str, f64)], y: f64) -> Vec<(f64, f64, String)> {
    let mut texts = Vec::new();
    for (heading, x) in headings {
        match heading.split_once(' ') {
            Some((a, b)) => {
                texts.extend([(*x, y + 5.5, a.to_owned()), (*x, y - 5.5, b.to_owned())])
            }
            None => texts.push((*x, y, (*heading).to_owned())),
        }
    }
    texts
}

fn page_with(texts: &[(f64, f64, String)]) -> Vec<u8> {
    let texts: Vec<_> = texts.iter().map(|(x, y, t)| (*x, *y, t.as_str())).collect();
    file_of(&[placed(&texts)])
}

fn put(texts: &mut Vec<(f64, f64, String)>, headings: &[(&str, f64)], y: f64, row: &str) {
    for (cell, (_, x)) in row.split('|').map(str::trim).zip(headings) {
        if !cell.is_empty() {
            texts.push((*x, y, cell.to_owned()));
        }
    }
}

#[test]
fn a_list_of_one_slalom_run_is_read() {
    let headings = [
        ("Rank", 30.0),
        ("Bib No.", 65.0),
        ("Name", 100.0),
        ("Ctry.", 230.0),
        ("Club", 270.0),
        ("Time", 370.0),
        ("Penalty Seconds", 410.0),
        ("Total Time", 460.0),
        ("Behind", 500.0),
        ("Q", 545.0),
    ];
    let mut texts = vec![
        (200.0, 800.0, "Weir Open 2030".to_owned()),
        (200.0, 780.0, "Heats 1st Run".to_owned()),
    ];
    let mut y = 750.0;
    for (class, rows) in [
        (
            "Women's Kayak (Sunday)",
            [
                "1|502|EXAMPLE Ann|U23 P|Pool Club|98.45|4|102.45|0.00|Q",
                "2|503|SAMPLE Bea|S NR|Upper Weir|101.93|4|105.93|+3.48|Q",
                "|504|MOCKUP Eve|J16K1M|Upper Weir|||DNS||",
            ],
        ),
        (
            "Men's Canoe",
            [
                "1|602|TESTER Cal|S P|Pool Club|105.00|0|105.00||Q",
                "2|603|SPECIMEN Dan|S P|Pool Club|125.10|52|177.10|+72.10|",
                "|604|DUMMY Hal|S P|Pool Club|99.00|2|DSQ-R||",
            ],
        ),
    ] {
        texts.push((40.0, y, class.to_owned()));
        y -= 25.0;
        texts.extend(canoe123(&headings, y));
        y -= 22.0;
        for row in rows {
            put(&mut texts, &headings, y, row);
            y -= 15.0;
        }
        y -= 10.0;
    }
    let list = list(&page_with(&texts));
    assert_eq!(list.event, "Weir Open 2030");
    assert_eq!(
        all(&list),
        [
            "Women's Kayak (Sunday) | EXAMPLE Ann | 1: 98.45 +4",
            "Women's Kayak (Sunday) | SAMPLE Bea | 1: 101.93 +4",
            "Women's Kayak (Sunday) | MOCKUP Eve | 1: DNS",
            "Men's Canoe | TESTER Cal | 1: 105.00 +0",
            "Men's Canoe | SPECIMEN Dan | 1: 125.10 +52",
            "Men's Canoe | DUMMY Hal | 1: 99.00 +2 DSQ",
        ]
    );
    let e = &list.entries;
    assert_eq!((e[0].boat, e[3].boat), (Some(K1), Some(C1)));
    assert_eq!((e[1].ranked, e[1].behind), (Some((2, 2)), Some(3.48)));

    // Wildwater: the same without penalties, and the class over the page.
    let headings = [
        ("Rank", 30.0),
        ("Bib No.", 65.0),
        ("Name", 100.0),
        ("Ctry.", 230.0),
        ("Time", 370.0),
        ("Behind", 420.0),
    ];
    let mut texts = vec![
        (200.0, 800.0, "Weir Sprint 2030".to_owned()),
        (200.0, 780.0, "C2 Men Final".to_owned()),
    ];
    texts.extend(canoe123(&headings, 750.0));
    for (y, row) in [
        (728.0, "1|1|EXAMPLE Ann / SAMPLE Bea|GBR|58.50|"),
        (713.0, "2|2|TESTER Cal / SPECIMEN Dan|GER|1:00.43|+1.93"),
    ] {
        put(&mut texts, &headings, y, row);
    }
    assert_eq!(
        all(&self::list(&page_with(&texts))),
        [
            "C2 Men Final | EXAMPLE Ann / SAMPLE Bea | 1: 58.50",
            "C2 Men Final | TESTER Cal / SPECIMEN Dan | 1: 60.43",
        ]
    );
}

#[test]
fn a_table_with_both_slalom_runs_is_read() {
    let headings = [
        ("Rk", 30.0),
        ("Bib No.", 50.0),
        ("Name", 80.0),
        ("Ctry.", 200.0),
        ("Time", 240.0),
        ("Pen. Sec.", 280.0),
        ("Total Time", 310.0),
        ("Rk", 345.0),
        ("Time", 370.0),
        ("Pen. Sec.", 410.0),
        ("Total Time", 440.0),
        ("Rk", 475.0),
        ("Time", 500.0),
        ("Behind", 540.0),
    ];
    for bands in [
        ["1st Run", "2nd Run", "Best"],
        ["Run 1", "Run 2", "Overall"],
    ] {
        let mut texts = vec![(200.0, 800.0, "Weir Ranking 2030".to_owned())];
        texts.push((40.0, 780.0, "Women's Canoe".to_owned()));
        for (band, x) in bands.into_iter().zip([275.0, 405.0, 515.0]) {
            texts.push((x, 762.0, band.to_owned()));
        }
        texts.extend(canoe123(&headings, 744.0));
        for (y, row) in [
            (
                722.0,
                "1|35|EXAMPLE Ann|ITA|86.58|0|86.58|1|89.30|2|91.30|6|86.58|",
            ),
            (
                707.0,
                "2|36|SAMPLE Bea|GBR|DNF||||88.00|2|90.00|2|90.00|+3.42",
            ),
            (692.0, "|37|TESTER Cal|GBR|||DNS||||DNS|||"),
        ] {
            put(&mut texts, &headings, y, row);
        }
        assert_eq!(
            all(&list(&page_with(&texts))),
            [
                "Women's Canoe | EXAMPLE Ann | 1: 86.58 +0, 2: 89.30 +2",
                "Women's Canoe | SAMPLE Bea | 1: DNF, 2: 88.00 +2",
                "Women's Canoe | TESTER Cal | 1: DNS, 2: DNS",
            ],
            "{bands:?}"
        );
    }
}

#[test]
fn german_and_spanish_headings_are_read() {
    let headings = [
        ("Rg", 30.0),
        ("Start Nummer", 50.0),
        ("Name", 90.0),
        ("Kürzel", 200.0),
        ("Verein", 240.0),
        ("Fahrzeit", 320.0),
        ("Str. Sek.", 365.0),
        ("Gesamt Zeit", 395.0),
        ("Fahrzeit", 440.0),
        ("Str. Sek.", 485.0),
        ("Gesamt Zeit", 515.0),
        ("Gesamt Zeit", 560.0),
        ("Rückstand", 600.0),
    ];
    let mut texts = vec![
        (200.0, 800.0, "Wehrpokal 2030".to_owned()),
        (40.0, 780.0, "Herren Ü30-Ü45 K1".to_owned()),
        (360.0, 762.0, "1. Lauf".to_owned()),
        (480.0, 762.0, "2. Lauf".to_owned()),
        (560.0, 762.0, "Gesamt".to_owned()),
    ];
    texts.extend(canoe123(&headings, 744.0));
    for (y, row) in [
        (
            722.0,
            "1|35|EXAMPLE Dan (Ü40)|ABC|Pool Club|86,58|0|86,58|89,30|2|91,30|86,58|",
        ),
        (
            707.0,
            "2|36|TESTER Cal|ABC|Pool Club|98,45|4|102,45|||DNS|102,45|+15,87",
        ),
    ] {
        put(&mut texts, &headings, y, row);
    }
    let list = list(&page_with(&texts));
    assert_eq!(
        all(&list),
        [
            "Herren Ü30-Ü45 K1 | EXAMPLE Dan (Ü40) | 1: 86.58 +0, 2: 89.30 +2",
            "Herren Ü30-Ü45 K1 | TESTER Cal | 1: 98.45 +4, 2: DNS",
        ]
    );
    assert_eq!(
        offers(&list, &[("Dan Example", K1, Some(86.6))]),
        [sure(0, 0)]
    );
    let text = "CLASIFICATORIA K1 HOMBRE VETERANO\nPos.,Dor.,Nombre,Club,Tiempo,Pen.,Total,Dif.,Q,Puntos\n1,5,Dan Example,Pool Club,98.45,4,102.45,,Q,50\n";
    assert_eq!(
        all(&self::list(text.as_bytes())),
        ["CLASIFICATORIA K1 HOMBRE VETERANO | Dan Example | 1: 98.45 +4"]
    );
}

#[test]
fn a_club_spreadsheet_with_numbers_in_its_headings_is_read() {
    // A mini slalom with handicaps, penalties before times, and one order for
    // all classes.
    let text = "Pool Mini Slalom 1\nPos,Bib,Name,Order,Class,Age,Club,H'cap,Pen 1,Time 1,Total 1,Pen 2,Time 2,Total 2,Best,Points,\n1,G9,Ann Example,24,Div 2 K1W,J12,Pool Club,50,0,110.2,60.2,2,108.1,60.1,60.1,5,1\n2,G10,Bea Sample,25,Div 4 C1M,J14,Pool Club,60,8,121.8,69.8,4,121.7,65.7,65.7,3,1\n3,G11,Cal Tester,26,Div 2 K1W,J14,Pool Club,50,0,DNS,,0,999.0,949.0,949.0,,2\n";
    let list = list(text.as_bytes());
    assert_eq!(list.event, "Pool Mini Slalom 1");
    assert_eq!(
        all(&list),
        [
            "Div 2 K1W | Ann Example | 1: 110.20 +0, 2: 108.10 +2",
            "Div 4 C1M | Bea Sample | 1: 121.80 +8, 2: 121.70 +4",
            "Div 2 K1W | Cal Tester | 1: +0 DNS, 2: +0",
        ]
    );
    // The best time first, and "Raw" for the time.
    let text = "Bib,Name,Class,Age Group,Best Time,Raw 1,Pen 1,Total 1,Raw 2,Pen 2,Total 2\n5,Ann Example,K1W,U16,91.123,89.123,2,91.123,95.5,0,95.5\n";
    assert_eq!(
        all(&self::list(text.as_bytes())),
        ["K1W | Ann Example | 1: 89.12 +2, 2: 95.50 +0"]
    );
}
