"""Makes the backgrounds, panels, buttons and signs of the skins from the game's art: UI_DIR OUT."""
import random
import sys
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps, ImageStat

SIZE = (1600, 1000)
# The screen, how much of its light stays, and the tint of the panel.
SCREENS = {
    "fire": ("loading_screen_11.jpg", 0.36, (74, 30, 24)),
    "north": ("loading_screen_06.jpg", 0.27, (30, 44, 56)),
    "forest": ("loading_screen_05.jpg", 0.29, (36, 46, 24)),
}

BUTTONS = {
    "copper": ("button_04_default.png", "button_04_hovered.png"),
    "steel": ("button_tab_default.png", "button_tab_hovered.png"),
    "leather": ("list_item_02.png", "list_item_02_hovered.png"),
    "gold": ("lvl_up_button_default.png", "lvl_up_button_hovered.png"),
}

# Of the grey ones: the darkest and the lightest, as they are and under the mouse.
TINTED = {
    "iron": (((4, 4, 5), (150, 152, 156)), ((16, 17, 19), (214, 218, 224))),
    "crimson": (((14, 2, 2), (200, 74, 56)), ((40, 4, 4), (255, 120, 92))),
    "moss": (((4, 9, 3), (128, 160, 84)), ((12, 26, 8), (178, 214, 120))),
    "azure": (((2, 7, 14), (96, 146, 190)), ((6, 20, 38), (142, 196, 240))),
}

# Of notices, by numbers of the game's pictures of what happens to settlements.
SIGNS = {"unfinished": 6, "updated": 45}

# The darkest and the lightest of rows of lists in each skin.
ROWS = {
    "wood": ((8, 6, 4), (66, 50, 32)),
    "fire": ((10, 5, 4), (78, 36, 28)),
    "north": ((5, 7, 9), (42, 60, 74)),
    "forest": ((6, 8, 4), (48, 60, 32)),
    "parchment": ((150, 116, 70), (246, 234, 206)),
}


def centered(button):
    """Its shadow makes it look shifted from the text."""
    box = button.getchannel("A").point(lambda a: 255 * (a > 200)).getbbox()
    return ImageChops.offset(button, 0, round((button.height - box[1] - box[3]) / 2))


def warning():
    """The game's own one is too small."""
    n = 4
    sign = Image.new("RGBA", (56 * n, 56 * n))
    draw = ImageDraw.Draw(sign)
    draw.ellipse([v * n for v in (2, 2, 54, 54)], fill=(40, 4, 2, 255))
    for i in range(24 * n):
        left = 1 - i / (24 * n)
        draw.ellipse([v * n + d * i for d, v in zip((1, 1, -1, -1), (4, 4, 52, 52))],
                     fill=(int(214 - 84 * left), int(16 - 10 * left), 6, 255))
    white = (250, 240, 232, 255)
    draw.polygon([v * n for v in (23, 12, 33, 12, 31, 34, 25, 34)], fill=white)
    draw.ellipse([v * n for v in (23.5, 37, 32.5, 46)], fill=white)
    return sign.resize((56, 56), Image.LANCZOS)


def widened(frame, size):
    """Its corners at those of the size, its sides without drops between them."""
    (w, h), (width, height) = frame.size, size
    left, right, low = 40, 54, 20
    tall = Image.new(frame.mode, (w, height))
    tall.paste(frame.crop((0, 0, w, height - low)), (0, 0))
    tall.paste(frame.crop((0, h - low, w, h)), (0, height - low))
    wide = tall.crop((200, 0, 201, height)).resize(size)
    wide.paste(tall.crop((0, 0, left, height)), (0, 0))
    wide.paste(tall.crop((w - right, 0, w, height)), (width - right, 0))
    # The line below is lighter by the corner.
    line = wide.crop((200, height - low, 201, height)).resize((left - 16, low))
    wide.paste(line, (16, height - low))
    return wide


def taller(frame, height, top, low):
    """Only what is between the top and the low part is stretched."""
    w, h = frame.size
    tall = Image.new(frame.mode, (w, height))
    tall.paste(frame.crop((0, 0, w, top)), (0, 0))
    tall.paste(frame.crop((0, top, w, h - low)).resize((w, height - top - low)), (0, top))
    tall.paste(frame.crop((0, h - low, w, h)), (0, height - low))
    return tall


def grown(ui, row):
    """The row with the texture of a large panel, else it has too little for a tall card."""
    edge = 40
    panel = Image.open(ui / "skin/dialog_panel_02.png").convert("L")
    half = panel.crop((edge, edge, panel.width - edge, panel.height - edge))
    texture = Image.new("L", (half.width * 2, half.height))
    texture.paste(half, (0, 0))
    texture.paste(ImageOps.mirror(half), (half.width, 0))
    # Without its slow shades, those are seen when it repeats.
    shades = texture.filter(ImageFilter.GaussianBlur(24))
    texture = ImageChops.subtract(texture, shades, 0.5, 128).crop((0, 0, row.width, half.height))
    was = ImageStat.Stat(texture)
    need = ImageStat.Stat(row.crop((edge, edge, row.width - edge, row.height - edge)))
    scale = need.stddev[0] / was.stddev[0]
    texture = texture.point(lambda v: int((v - was.mean[0]) * scale + need.mean[0]))
    mask = Image.new("L", texture.size)
    for i in range(16, edge):
        mask.paste(255 * (i - 15) // (edge - 16), (i, i, mask.width - i, mask.height - i))
    whole = taller(row, texture.height, edge, edge)
    whole.paste(texture, (0, 0), mask)
    return whole


def rows(ui, out):
    """Rows of lists, the same under the mouse, and those that warn, with blood on the frame."""
    plain = Image.open(ui / "skin/list_item_03.png").convert("L")
    bloody = Image.open(ui / "skin/result_panel_03.png").convert("RGB")
    red, green, _ = bloody.split()
    blood = ImageChops.subtract(red, green).point(lambda v: min(255, v * 4 if v > 24 else 0))
    grey = grown(ui, ImageOps.autocontrast(plain, 1))
    bloody, blood = (taller(widened(i, plain.size), grey.height, 80, 20) for i in (bloody, blood))
    for name, (dark, light) in ROWS.items():
        row = ImageOps.colorize(grey, dark, light)
        row.save(out / f"row_{name}.jpg", quality=92)
        lit = 1.08 if name == "parchment" else 1.45
        bright = row.point(lambda v, lit=lit: min(255, int(v * lit)))
        bright.save(out / f"row_{name}_hovered.jpg", quality=92)
        row.paste(bloody, (0, 0), blood)
        row.save(out / f"alarm_{name}.jpg", quality=92)


def scroll(ui):
    """The scroll of contracts in the frame of other signs."""
    sign = Image.open(ui / "settlement_status/settlement_effect_11.png").convert("RGBA")
    ImageDraw.Draw(sign).ellipse((5, 5, 50, 50), fill=(38, 32, 28, 255))
    paper = Image.open(ui / "icons/contract_scroll.png").convert("RGBA")
    sign.alpha_composite(paper, ((56 - paper.width) // 2, (56 - paper.height) // 2))
    return sign


def parchment(ui):
    """The sheet with torn edges all around and without its seal."""
    sheet = Image.open(ui / "skin/panel_quest4.png").convert("RGBA")
    box = sheet.getchannel("A").point(lambda a: 255 * (a > 200)).crop((0, 0, 364, 440)).getbbox()
    top = sheet.crop((box[0], box[1], box[2], 330))
    whole = Image.new("RGBA", (top.width, top.height * 2))
    whole.paste(top, (0, 0))
    whole.paste(ImageOps.flip(top), (0, top.height))
    return whole


def torn(paper, size):
    """A small one of the sheet in skin.rs."""
    teeth = noise(SIZE, 4).crop((0, 0, *size)).load()
    sheet = ImageOps.fit(paper, size).convert("RGBA")
    pixels = sheet.load()
    for x in range(size[0]):
        for y in range(size[1]):
            edge = min(x, y, size[0] - 1 - x, size[1] - 1 - y)
            if edge < 8:
                light = 0.3 + 0.7 * edge / 8
                there = 255 * (edge >= teeth[x, y] / 60)
                pixels[x, y] = (*(int(c * light) for c in pixels[x, y][:3]), there)
    return sheet


def noise(size, seed):
    grey = Image.frombytes("L", size, random.Random(seed).randbytes(size[0] * size[1]))
    return ImageOps.autocontrast(grey, 1)


def tinted_panel(ui, dark, light):
    panel = Image.open(ui / "skin/dialog_panel_02.png").convert("RGBA")
    tinted = ImageOps.colorize(ImageOps.autocontrast(panel.convert("L"), 1), dark, light)
    tinted.putalpha(panel.getchannel("A"))
    return tinted


def small(ui, out):
    """The backgrounds to choose from: scaling the large ones each time is slow."""
    # As planks() in skin.rs
    half = Image.open(ui / "skin/dialog_background_01.png").convert("RGB")
    half = half.crop((155, 125, 870, 703))
    wood = Image.new("RGB", (half.width * 2, half.height))
    wood.paste(half, (0, 0))
    wood.paste(ImageOps.mirror(half), (half.width, 0))
    backs = {b.stem[5:]: Image.open(b) for b in out.glob("back_*.jpg")}
    for name, back in {"wood": wood, "parchment": wood, **backs}.items():
        back = ImageOps.fit(back, (304, 190))
        if name == "parchment":
            paper = torn(Image.open(out / "parchment.png"), (244, 160))
            back.paste(paper, (48, 18), paper)
        back.save(out / f"small_{name}.jpg", quality=92)


def main(ui, out):
    for name, files in BUTTONS.items():
        for file, end in zip(files, ("", "_hovered")):
            button = Image.open(ui / "skin" / file).convert("RGBA")
            if name == "leather":
                # The others have empty edges
                button = ImageOps.expand(button, 6, (0, 0, 0, 0))
            centered(button).save(out / f"button_{name}{end}.png")
    for name, tints in TINTED.items():
        grey = centered(Image.open(ui / "skin/button_04_inactive.png").convert("RGBA"))
        for (dark, light), end in zip(tints, ("", "_hovered")):
            button = ImageOps.colorize(ImageOps.autocontrast(grey.convert("L"), 0.5), dark, light)
            button.putalpha(grey.getchannel("A"))
            button.save(out / f"button_{name}{end}.png")
    pressed = Image.open(ui / "skin/button_02_pressed.png").convert("RGBA")
    centered(pressed).save(out / "button_pressed.png")
    rows(ui, out)
    warning().save(out / "sign_warning.png")
    for name, number in SIGNS.items():
        sign = Image.open(ui / f"settlement_status/settlement_effect_{number:02}.png")
        sign.save(out / f"sign_{name}.png")
    scroll(ui).save(out / "sign_english.png")
    Image.open(ui / "skin/dialog_panel_02.png").save(out / "panel_wood.png")
    for name, (screen, light, tint) in SCREENS.items():
        back = ImageOps.fit(Image.open(ui / "screens" / screen).convert("RGB"), SIZE)
        if name == "fire":
            # Its night is blue.
            red = ImageOps.colorize(back.convert("L"), "black", (255, 150, 110), (150, 40, 28))
            back = Image.blend(back, red, 0.65)
        back.point(lambda v, light=light: int(v * light)).save(out / f"back_{name}.jpg", quality=88)
        tinted_panel(ui, (6, 6, 6), tint).save(out / f"panel_{name}.png")
    parchment(ui).save(out / "panel_parchment.png")
    small(ui, out)


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
