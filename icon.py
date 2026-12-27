"""Make the program's icon of all sizes from icon.png.

Usage: icon.py OUT  -- writes OUT.png and OUT.ico
"""
import sys
from pathlib import Path
from PIL import Image, ImageFilter

SIZES = 16, 24, 32, 48, 64, 128, 256


def sized(whole, side):
    small = whole.resize((side, side), Image.LANCZOS)
    return small.filter(ImageFilter.UnsharpMask(0.6, 60, 0)) if side < 64 else small


def main(out):
    whole = Image.open(Path(__file__).with_name("icon.png")).convert("RGBA")
    *small, large = [sized(whole, side) for side in SIZES]
    large.save(f"{out}.png")
    large.save(f"{out}.ico", sizes=[(s, s) for s in SIZES], append_images=small)


main(*sys.argv[1:])
