"""Values and pictures in ui/ and stream/ui/ follow the scale of theme.slint."""
import re
from pathlib import Path

HOME = Path(__file__).resolve().parents[1]
FILES = sorted([*HOME.glob("ui/*.slint"), *HOME.glob("stream/ui/*.slint")])
LINES = [(f"{file.name}: {line.strip()}", line.strip())
         for file in FILES if file.name != "theme.slint"
         for line in file.read_text().splitlines()]

GAPS = re.compile(r"(padding|spacing)(-\w+)?: ")
# Letters and glyphs have some space of their own, it's taken off by a few pixels.
RAW = re.compile(r"\b[1-9]\d+(\.\d+)?px")
# Art that repeats its middle, or is drawn in as many pixels as it takes.
FRAME = re.compile(r"Skin\.(panel|row|row-hovered|alarm)\b")

# Drawn in as many pixels as it takes, or cut into nine.
FITS = re.compile(r"Pics\.|root\.art\b|Skin\.(panel|row|alarm|button|plate|input|option|slider)\b")


def bad(is_bad):
    return [told for told, line in LINES if is_bad(line)]


def test_gaps_are_of_the_scale():
    assert bad(lambda line: GAPS.match(line) and RAW.search(line)) == []


def test_font_sizes_are_of_the_scale():
    assert bad(lambda line: re.match(r"(default-)?font-size: ", line) and RAW.search(line)) == []


def test_colors_are_of_the_theme():
    assert bad(lambda line: re.search(r"#[0-9a-f]{3,8}\b", line)) == []


def test_frames_are_not_stretched():
    found = []
    for file in FILES:
        element = ""
        for line in file.read_text().splitlines():
            opened = re.search(r"([\w-]+) \{$", line)
            element = opened[1] if opened else element
            if FRAME.search(line) and element != "Tiled" and file.name != "theme.slint":
                found.append(f"{file.name}: {line.strip()}")
    assert found == []


def test_pictures_keep_their_shape():
    found = []
    for file in FILES:
        lines = file.read_text().splitlines()
        for i, line in enumerate(lines):
            if not re.match(r"\s+source: ", line) or FITS.search(line):
                continue
            depth = re.match(r"\s+", line)[0]
            # The other lines of the same element
            near = "\n".join(lines[max(0, i - 6):i + 7])
            if not re.search(rf"^{depth}image-fit: (cover|contain);", near, re.M):
                found.append(f"{file.name}: {line.strip()}")
    assert found == []
