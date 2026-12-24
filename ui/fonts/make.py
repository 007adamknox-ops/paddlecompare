#!/usr/bin/env python3
"""Makes symbols.ttf: every special character the app shows, out of Google's Noto
fonts (SIL Open Font License, see OFL.txt).

The Windows and macOS interface fonts lack many of them and would show empty
squares. Run this after using a new one (`cargo test` says when); it needs
python3-fonttools and Fedora's Noto fonts.
"""

import pathlib
import re
import subprocess
import tempfile

from fontTools import merge, subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.scaleUpem import scale_upem
from fontTools.varLib import instancer

HERE = pathlib.Path(__file__).parent
ROOT = HERE.parent.parent
# The first one that has a character draws it.
SOURCES = [
    "Noto Sans",
    "Noto Sans Symbols 2",
    "Noto Sans Symbols",
    "Noto Sans Math",
    "Noto Sans Mono",
    "Noto Emoji",
]


def wanted():
    """What `used_symbols` in src/app/fonts.rs finds too."""
    found = set()
    for path in [*ROOT.glob("ui/**/*.slint"), *ROOT.glob("src/**/*.rs")]:
        code = re.sub(r"//.*", "", path.read_text())
        found |= {ord(c) for c in code if is_symbol(ord(c))}
    return found


def is_symbol(c):
    # Letters of other languages come from the system's own fonts.
    return 0x2010 <= c <= 0x2BFF or 0x1F000 <= c <= 0x1FAFF


def main():
    left = wanted()
    parts = []
    with tempfile.TemporaryDirectory() as folder:
        for family in SOURCES:
            file = subprocess.run(
                ["fc-match", "-f", "%{file}|%{family}", f"{family}:regular:color=false"], capture_output=True, text=True, check=True
            ).stdout.split("|")
            assert family in file[1].split(","), f"{family} is not installed"
            font = TTFont(file[0])
            here = left & set(font.getBestCmap())
            if not here:
                continue
            left -= here
            if "fvar" in font:
                font = instancer.instantiateVariableFont(font, {a.axisTag: a.defaultValue for a in font["fvar"].axes})
            options = subset.Options(layout_features=[], hinting=False, notdef_outline=True, glyph_names=False)
            options.drop_tables += ["GSUB", "GPOS", "GDEF", "MATH", "STAT", "DSIG", "vhea", "vmtx", "VORG"]
            cut = subset.Subsetter(options)
            cut.populate(unicodes=here)
            cut.subset(font)
            scale_upem(font, 1000)
            part = pathlib.Path(folder, f"{len(parts)}.ttf")
            font.save(part)
            parts.append(str(part))
            print(f"{family}: {''.join(map(chr, sorted(here)))}")
        assert not left, f"no font has {[f'U+{c:04X}' for c in sorted(left)]}"
        font = merge.Merger().merge(parts)

    # No taller than the interface fonts, or lines with a symbol would grow.
    for table, names in [("hhea", ("ascent", "descent")), ("OS/2", ("sTypoAscender", "sTypoDescender"))]:
        setattr(font[table], names[0], 950)
        setattr(font[table], names[1], -240)
    font["hhea"].lineGap = font["OS/2"].sTypoLineGap = 0
    font["OS/2"].usWinAscent, font["OS/2"].usWinDescent = 950, 240
    font["head"].created = font["head"].modified = 0
    font.recalcTimestamp = False
    names = font["name"]
    names.names = []
    for number, text in {
        0: "Copyright the Noto Project Authors and Google Inc.",
        1: "PaddleCompare Symbols",
        2: "Regular",
        3: "PaddleCompare Symbols",
        4: "PaddleCompare Symbols",
        5: "Version 1.0",
        6: "PaddleCompareSymbols-Regular",
        13: "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
        14: "https://openfontlicense.org",
    }.items():
        names.setName(text, number, 3, 1, 0x409)
    font.save(HERE / "symbols.ttf")


main()
