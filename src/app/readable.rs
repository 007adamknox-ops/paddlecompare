//! Test: small text stands out from what it is written on, in both themes.

use slint::{Color, ComponentHandle};

slint::slint! {
    #[edition = "1.19"]
    import { Theme } from "../../ui/theme.slint";
    export { Theme }
    export component Colours inherits Window { }
}

/// Colours that text is written on, with their names.
type Grounds<'a> = &'a [(&'a str, Color)];

/// The contrast of two colours, from 1 (the same) to 21 (black on white), as
/// the WCAG guidelines for accessible pages work it out.
fn contrast(a: Color, b: Color) -> f64 {
    let light = |c: Color| {
        let part = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.red()) + 0.7152 * part(c.green()) + 0.0722 * part(c.blue())
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn small_text_is_readable_in_both_themes() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = Colours::new().expect("window");
    let t = ui.global::<Theme>();
    let mut poor = Vec::new();
    for light in [false, true] {
        t.set_light(light);
        // Behind everything that has no colour of its own (Slint's Fluent style).
        let window = if light {
            Color::from_rgb_u8(0xfa, 0xfa, 0xfa)
        } else {
            Color::from_rgb_u8(0x1c, 0x1c, 0x1c)
        };
        let panels = [
            ("window", window),
            ("bg0", t.get_bg0()),
            ("bg0b", t.get_bg0b()),
            ("bg1", t.get_bg1()),
            ("bg1b", t.get_bg1b()),
            ("page", t.get_page()),
            ("graph", t.get_graph()),
        ];
        let rows = [
            ("window", window),
            ("bg1b", t.get_bg1b()),
            ("row", t.get_row()),
            ("row-hover", t.get_row_hover()),
            ("row-pressed", t.get_row_pressed()),
        ];
        let buttons = [("button", t.get_button()), ("bg3", t.get_bg3())];
        let selected = [("selected", t.get_selected())];
        let bars = |c| [("its bar", c)];
        let pairs: [(&str, Color, Grounds); 19] = [
            ("text", t.get_text(), &panels),
            ("text", t.get_text(), &rows),
            ("text-strong", t.get_text_strong(), &selected),
            ("soft", t.get_soft(), &selected),
            ("subtle", t.get_subtle(), &panels),
            ("subtle", t.get_subtle(), &buttons),
            ("muted", t.get_muted(), &panels),
            ("dim", t.get_dim(), &panels),
            ("dim", t.get_dim(), &rows),
            ("dim2", t.get_dim2(), &panels),
            ("faint", t.get_faint(), &rows[..3]),
            ("caption", t.get_caption(), &buttons),
            ("hint", t.get_hint(), &panels),
            ("warn", t.get_warn(), &panels),
            ("warn", t.get_warn(), &selected),
            ("good", t.get_good(), &rows[..2]),
            ("error", t.get_error_ink(), &bars(t.get_error_bar())),
            ("notice", t.get_notice_ink(), &bars(t.get_notice_bar())),
            (
                "recovery",
                t.get_recovery_ink(),
                &bars(t.get_recovery_bar()),
            ),
        ];
        for (name, ink, grounds) in pairs {
            for (ground, color) in grounds {
                let c = contrast(ink, *color);
                if c < 4.5 {
                    let theme = if light { "light" } else { "dark" };
                    poor.push(format!("{theme}: {name} on {ground} {c:.1}"));
                }
            }
        }
    }
    assert!(poor.is_empty(), "{poor:#?}");
}
