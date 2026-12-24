//! The symbols on the app's buttons, for systems whose interface font lacks them:
//! Windows and macOS would show empty squares.

use std::sync::Arc;

use slint::fontique_012::{fontique, shared_collection};

/// Made by ui/fonts/make.py.
static SYMBOLS: &[u8] = include_bytes!("../../ui/fonts/symbols.ttf");

/// Call before the window is made. Text first uses the system's interface font;
/// what that lacks is looked up in the generic sans-serif family, so there.
pub fn add_symbols() {
    let mut fonts = shared_collection();
    let added = fonts.register_fonts(fontique::Blob::new(Arc::new(SYMBOLS)), None);
    fonts.append_generic_families(
        fontique::GenericFamily::SansSerif,
        added.iter().map(|(family, _)| *family),
    );
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use ab_glyph::{Font, FontRef};

    /// The symbols in a source file, comments aside. ui/fonts/make.py finds them the same way.
    fn used_symbols(source: &str, found: &mut BTreeSet<char>) {
        let is_symbol = |c: &char| matches!(c, '\u{2010}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FAFF}');
        for line in source.lines() {
            let code = line.split("//").next().unwrap_or_default();
            found.extend(code.chars().filter(is_symbol));
        }
    }

    fn read_sources(folder: &Path, found: &mut BTreeSet<char>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                read_sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "slint" || e == "rs") {
                used_symbols(&std::fs::read_to_string(&path).unwrap(), found);
            }
        }
    }

    #[test]
    fn every_symbol_in_the_app_comes_with_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut used = BTreeSet::new();
        read_sources(&root.join("ui"), &mut used);
        read_sources(&root.join("src"), &mut used);
        // Settings, undo and the menus' arrows: the search itself works.
        for c in ['⚙', '↶', '▾'] {
            assert!(used.contains(&c), "{c} not found in the sources");
        }
        let font = FontRef::try_from_slice(super::SYMBOLS).unwrap();
        let missing: Vec<char> = used
            .into_iter()
            .filter(|c| font.glyph_id(*c).0 == 0)
            .collect();
        assert!(
            missing.is_empty(),
            "run ui/fonts/make.py: it lacks {missing:?}"
        );
    }
}
