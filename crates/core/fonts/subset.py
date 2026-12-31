"""Makes STIXTwoMath-subset.ttf from STIX Two Math (github.com/stipub/stixfonts, OFL 1.1).

    python3 crates/core/fonts/subset.py STIXTwoMath-Regular.ttf

Needs fontTools. Run it again after a character is added to src/math/symbols.rs: a test of the
core fails while the font lacks a character that a command names.
"""
import pathlib
import re
import sys

from fontTools import subset

here = pathlib.Path(__file__).parent
symbols = (here / "../src/math/symbols.rs").read_text("utf-8")
chars = {c for text in re.findall(r'"((?:[^"\\]|\\.|\\\n)*)"', symbols) for c in text if ord(c) > 126}
chars |= set("−∗′√⏞⏟⎴⎵\u20d7\u20d6\u20e1≠∉…⋯ı𝚤𝚥—–‘’“”·×÷¬")
for first, last in (0x20, 0x7E), (0x1D400, 0x1D7FF), (0x391, 0x3F6), (0x2102, 0x2138), (0x300, 0x30C), (0xC0, 0x17F):
    chars |= set(map(chr, range(first, last + 1)))
# Alphabets without a command: sans-serif bold and italic.
for first, last in (0x1D5D4, 0x1D66F), (0x1D756, 0x1D7CB), (0x1D7EC, 0x1D7F5):
    chars -= set(map(chr, range(first, last + 1)))

options = subset.Options(layout_features=[], hinting=False)
options.drop_tables += ["GSUB", "GPOS", "GDEF", "DSIG", "STAT"]
font = subset.load_font(sys.argv[1], options)
maker = subset.Subsetter(options)
maker.populate(unicodes=map(ord, chars))
maker.subset(font)
subset.save_font(font, here / "STIXTwoMath-subset.ttf", options)
