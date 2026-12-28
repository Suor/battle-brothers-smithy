//! The game's art and fonts.
use crate::{Launcher, Look, Skin};
use image::{DynamicImage, Rgba, RgbaImage, imageops, imageops::FilterType};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, fontique_012};
use std::{cell::RefCell, collections::HashMap, ops::Range, sync::Arc};

macro_rules! files {
    ($($name:literal)*) => { [$(($name, include_bytes!(concat!("../skin/", $name)))),*] };
}

const ART: [(&str, &[u8]); 55] = files![
    "alarm_fire.jpg" "alarm_forest.jpg" "alarm_north.jpg" "alarm_wood.jpg"
    "arrow_left.png" "arrow_right.png" "back_fire.jpg" "back_forest.jpg" "back_north.jpg"
    "barber_textbox.png" "button_azure.png" "button_azure_hovered.png" "button_copper.png"
    "button_copper_hovered.png" "button_crimson.png" "button_crimson_hovered.png" "button_gold.png"
    "button_gold_hovered.png" "button_iron.png" "button_iron_hovered.png" "button_leather.png"
    "button_leather_hovered.png" "button_moss.png" "button_moss_hovered.png" "button_pressed.png"
    "button_steel.png" "button_steel_hovered.png" "dialog_background_01.png" "main_menu_logo.png"
    "panel_fire.png" "panel_forest.png" "panel_north.png" "panel_parchment.png" "panel_wood.png"
    "parchment.png" "row_fire.jpg" "row_fire_hovered.jpg" "row_forest.jpg"
    "row_forest_hovered.jpg" "row_north.jpg" "row_north_hovered.jpg"
    "row_wood.jpg" "row_wood_hovered.jpg" "sign_english.png"
    "sign_unfinished.png" "sign_updated.png" "sign_warning.png" "slider_button.png"
    "small_fire.jpg" "small_forest.jpg" "small_north.jpg" "small_parchment.jpg" "small_wood.jpg"
    "text_input_300x40_default.png" "text_input_300x40_selected.png"
];
/// Ids and names of the looks; their colors are in theme.slint.
pub const LOOKS: [(&str, &str, &str); 5] = [
    ("parchment", "Пергамент", "Parchment"),
    ("wood", "Дерево", "Wood"),
    ("fire", "Пожар", "Fire"),
    ("north", "Север", "North"),
    ("forest", "Чаща", "Forest"),
];
/// Those of buttons; the plain ones have no art.
pub const BUTTONS: [(&str, &str, &str); 9] = [
    ("copper", "Медные", "Copper"),
    ("steel", "Стальные", "Steel"),
    ("leather", "Кожаные", "Leather"),
    ("gold", "Золочёные", "Gilded"),
    ("iron", "Железные", "Iron"),
    ("crimson", "Багряные", "Crimson"),
    ("moss", "Зелёные", "Green"),
    ("azure", "Синие", "Blue"),
    ("plain", "Простые", "Plain"),
];
const FONTS: [(&str, &[u8]); 5] = files![
    "fonts/Cinzel-Bold.ttf" "fonts/FreeUniversal-Bold-edited.ttf"
    "fonts/FreeUniversal-BoldItalic.ttf" "fonts/FreeUniversal-Italic-edited.ttf"
    "fonts/FreeUniversal-Regular-edited.ttf"
];
pub const ICON: &[u8] = include_bytes!("../skin/icon.png");

fn decoded(bytes: &[u8]) -> RgbaImage {
    image::load_from_memory(bytes).unwrap().to_rgba8()
}

fn art(name: &str) -> RgbaImage {
    decoded(ART.iter().find(|(n, _)| n.split('.').next() == Some(name)).unwrap().1)
}

/// The bare boards of the game's window, with their mirror by the side for a wide place.
fn planks(window: &RgbaImage) -> RgbaImage {
    let (w, h) = (715, 578);
    let half = imageops::crop_imm(window, 155, 125, w, h).to_image();
    let mut both = RgbaImage::new(w * 2, h);
    imageops::replace(&mut both, &half, 0, 0);
    imageops::replace(&mut both, &imageops::flip_horizontal(&half), w as i64, 0);
    both
}

fn back(id: &str) -> DynamicImage {
    DynamicImage::ImageRgba8(match id {
        "wood" | "parchment" => planks(&art("dialog_background_01")),
        _ => art(&format!("back_{id}")),
    })
}

/// Goes there and back over `len`, so that a repeated picture has no seams.
fn mirrored(at: u32, len: u32) -> u32 {
    let at = at % (len * 2);
    if at < len { at } else { len * 2 - 1 - at }
}

fn image(rgb: &image::RgbImage) -> Image {
    let (w, h) = rgb.dimensions();
    Image::from_rgb8(SharedPixelBuffer::clone_from_slice(rgb.as_raw(), w, h))
}

/// Pictures are scaled, boards are laid one by another.
fn filled(id: &str, back: &DynamicImage, w: u32, h: u32) -> Image {
    if !matches!(id, "wood" | "parchment") {
        return image(&back.resize_to_fill(w, h, FilterType::Triangle).to_rgb8());
    }
    let back = back.to_rgb8();
    image(&image::RgbImage::from_fn(w, h, |x, y| {
        *back.get_pixel(mirrored(x, back.width()), mirrored(y, back.height()))
    }))
}

/// The background in as many pixels as asked for: scaled ones are slow to draw on each frame.
pub fn boards() -> impl Fn(&str, f32, f32) -> Image + 'static {
    let art = RefCell::new((String::new(), DynamicImage::default()));
    let made = RefCell::new((0, 0, Image::default()));
    move |id, w, h| {
        let (w, h) = ((w as u32).max(1), (h as u32).max(1));
        let (mut art, mut made) = (art.borrow_mut(), made.borrow_mut());
        let is_other = art.0 != id;
        if is_other {
            *art = (id.into(), back(id));
        }
        if is_other || (made.0, made.1) != (w, h) {
            *made = (w, h, filled(id, &art.1, w, h));
        }
        made.2.clone()
    }
}

/// Around a sheet, for its shadow.
const MARGIN: f32 = 4.0;
/// How far in the edge of a sheet is torn, and the size of its teeth.
const TORN: f32 = 14.0;
const TEETH: f32 = 11.0;

/// Smooth noise.
fn noise(x: f32, y: f32) -> f32 {
    let at = |x: f32, y: f32| {
        let mixed = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263);
        let mixed = (mixed ^ (mixed >> 13)).wrapping_mul(1274126177);
        (mixed ^ (mixed >> 16)) as u16 as f32 / 65535.0
    };
    let (left, top) = (x.floor(), y.floor());
    let smooth = |f: f32| f * f * (3.0 - 2.0 * f);
    let (fx, fy) = (smooth(x - left), smooth(y - top));
    let row = |y| at(left, y) * (1.0 - fx) + at(left + 1.0, y) * fx;
    row(top) * (1.0 - fy) + row(top + 1.0) * fy
}

/// The pixel of the paper `edge` inside its sheet: burnt by the edge, torn off, a shadow beyond.
fn torn(paper: Rgba8Pixel, x: f32, y: f32, edge: f32) -> Rgba8Pixel {
    let fine = TEETH * 0.4;
    let teeth = 0.6 * noise(x / TEETH, y / TEETH) + 0.6 * noise(x / fine, y / fine);
    let inside = edge - TORN * teeth;
    let there = (inside + 0.5).clamp(0.0, 1.0);
    let shadow = 0.6 * (inside.min(0.0) / 3.5).exp();
    let alpha = there + (1.0 - there) * shadow;
    let t = (edge / (TORN * 1.6)).clamp(0.0, 1.0);
    let light = (0.3 + 0.7 * t * t * (3.0 - 2.0 * t)) * there / alpha;
    let lit = |c: u8| (c as f32 * light) as u8;
    let Rgba8Pixel { r, g, b, .. } = paper;
    Rgba8Pixel::new(lit(r), lit(g), lit(b), (alpha * 255.0) as u8)
}

/// The rows of a sheet `w` by `h`.
fn sheet_of(paper: &SharedPixelBuffer<Rgba8Pixel>, w: u32, h: u32, rows: Range<u32>) -> Image {
    let (pw, ph) = (paper.width(), paper.height());
    let mut made = SharedPixelBuffer::new(w, rows.len() as u32);
    let columns: Vec<_> = (0..w).map(|x| mirrored(x, pw) as usize).collect();
    let band = MARGIN + TORN * 1.6;
    for (y, row) in rows.zip(made.make_mut_slice().chunks_exact_mut(w as usize)) {
        let from = &paper.as_slice()[(mirrored(y, ph) * pw) as usize..][..pw as usize];
        for (to, x) in row.iter_mut().zip(&columns) {
            *to = from[*x];
        }
        let over = y.min(h - 1 - y) as f32;
        let side = if over < band { w } else { (band as u32 + 1).min(w) };
        for x in (0..side).chain(side.max(w - side)..w) {
            let edge = over.min(x.min(w - 1 - x) as f32);
            if edge < band {
                let to = &mut row[x as usize];
                *to = torn(from[columns[x as usize]], x as f32, y as f32, edge - MARGIN);
            }
        }
    }
    Image::from_rgba8(made)
}

/// The parchment things lie on over the boards, in as many pixels as asked for: `tall` of its rows.
pub fn sheet() -> impl Fn(f32, f32, f32, f32) -> Image + 'static {
    let paper = std::cell::LazyCell::new(|| {
        let art = art("parchment");
        let (w, h) = (art.width() * 2, art.height() * 2);
        let large = imageops::resize(&art, w, h, FilterType::CatmullRom);
        SharedPixelBuffer::clone_from_slice(large.as_raw(), w, h)
    });
    let made = RefCell::new(std::collections::VecDeque::new());
    move |w, h, from, tall| {
        let key = [w, h, from, tall].map(|n| n as u32);
        let mut made = made.borrow_mut();
        if let Some((_, sheet)) = made.iter().find(|(k, _)| *k == key) {
            return Image::clone(sheet);
        }
        let [w, h, from, tall] = key;
        let sheet = sheet_of(&paper, w.max(1), h.max(1), from..from + tall.max(1));
        // Of a section and of a mod's page in a tall window
        made.truncate(7);
        made.push_front((key, sheet.clone()));
        sheet
    }
}

pub fn logo() -> impl Fn(f32, f32) -> Image + 'static {
    smoothed(art("main_menu_logo"))
}

pub fn icon() -> impl Fn(f32, f32) -> Image + 'static {
    smoothed(decoded(ICON))
}

/// The picture in as many pixels as asked for; there are only a few sizes of it.
fn smoothed(picture: RgbaImage) -> impl Fn(f32, f32) -> Image + 'static {
    let picture = DynamicImage::ImageRgba8(picture);
    let made = RefCell::new(HashMap::new());
    move |w, h| {
        let (w, h) = ((w as u32).max(1), (h as u32).max(1));
        let make = || {
            let i = picture.resize_exact(w, h, FilterType::CatmullRom).to_rgba8();
            Image::from_rgba8(SharedPixelBuffer::clone_from_slice(i.as_raw(), w, h))
        };
        made.borrow_mut().entry((w, h)).or_insert_with(make).clone()
    }
}

fn shown(i: RgbaImage) -> Image {
    let (w, h) = i.dimensions();
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(i.as_raw(), w, h))
}

/// Of a notice.
pub fn sign(name: &str) -> Image {
    shown(art(&format!("sign_{name}")))
}

/// Without the empty edges, for what is seen of it to stand in line with the rest.
fn trimmed(i: RgbaImage) -> RgbaImage {
    let seen = |(x, y, p): (u32, u32, &image::Rgba<u8>)| (p.0[3] > 100).then_some((x, y));
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y) in i.enumerate_pixels().filter_map(seen) {
        (left, right) = (left.min(x), right.max(x));
        (top, bottom) = (top.min(y), bottom.max(y));
    }
    imageops::crop_imm(&i, left, top, right + 1 - left, bottom + 1 - top).to_image()
}

/// `edge` by each side keeps its size when the art is stretched.
fn cut(name: &str, edge: u16) -> Image {
    let mut i = shown(trimmed(art(name)));
    i.set_nine_slice_edges(edge, edge, edge, edge);
    i
}

/// Of cards. Two of them fit into the lowest one, else they are drawn one over another.
pub const ROW_EDGE: u16 = 36;

/// The art of a frame of any size, for `Tiled`: the middle goes with its mirror, so it repeats with
/// no seams. `edges` are from the top, the right, the bottom and the left.
fn framed(i: RgbaImage, edges: [u16; 4]) -> Image {
    let [top, right, bottom, left] = edges.map(u32::from);
    let (across, down) = (i.width() - left - right, i.height() - top - bottom);
    let from = |at: u32, edge: u32, len: u32| match at.checked_sub(edge) {
        None => at,
        Some(inside) if inside < len * 2 => edge + mirrored(inside, len),
        _ => at - len,
    };
    let twice = RgbaImage::from_fn(i.width() + across, i.height() + down, |x, y| {
        *i.get_pixel(from(x, left, across), from(y, top, down))
    });
    let mut twice = shown(twice);
    let [top, right, bottom, left] = edges;
    twice.set_nine_slice_edges(top, right, bottom, left);
    twice
}

/// A card on the parchment: the paper is seen through, a bit darker and outlined by a pen.
fn inked(ink: [u8; 3], depth: f32) -> RgbaImage {
    const SIZE: u32 = 480;
    RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let edge = x.min(y).min(SIZE - 1 - x).min(SIZE - 1 - y) as f32 + 0.5;
        let (x, y) = (x as f32, y as f32);
        let shaky = edge + 1.4 * (noise(x / 22.0, y / 22.0) - 0.5);
        let flow = 0.6 + 0.4 * noise(x / 14.0 + 99.0, y / 14.0);
        let line = |at: f32, half: f32| (half + 0.5 - (shaky - at).abs()).clamp(0.0, 1.0) * flow;
        let inside = (shaky - 2.0).clamp(0.0, 1.0);
        let wash = inside * depth * (0.09 + 0.16 * (-edge / 9.0).exp());
        let clear = (1.0 - wash) * (1.0 - 0.9 * line(2.0, 0.8)) * (1.0 - 0.5 * line(5.0, 0.2));
        Rgba([ink[0], ink[1], ink[2], ((1.0 - clear) * 255.0) as u8])
    })
}

/// Of a kind, as they are and under the mouse.
fn buttons(kind: &str) -> [Image; 2] {
    match kind {
        "plain" => Default::default(),
        _ => ["", "_hovered"].map(|end| cut(&format!("button_{kind}{end}"), 9)),
    }
}

/// The one of the id, else the first.
fn known(all: &[(&'static str, &str, &str)], id: &str) -> &'static str {
    all.iter().find(|l| l.0 == id).unwrap_or(&all[0]).0
}

pub fn wear(ui: &Launcher, id: &str) {
    let (skin, id) = (ui.global::<Skin>(), known(&LOOKS, id));
    let of = |name: &str| trimmed(art(name));
    skin.set_panel(framed(of(&format!("panel_{id}")), [40; 4]));
    let [row, hovered, alarm] = match id {
        "parchment" => [([96, 56, 22], 1.0), ([96, 56, 22], 1.8), ([150, 20, 8], 1.2)]
            .map(|(ink, depth)| inked(ink, depth)),
        _ => [format!("row_{id}"), format!("row_{id}_hovered"), format!("alarm_{id}")]
            .map(|name| of(&name)),
    };
    skin.set_row(framed(row, [ROW_EDGE; 4]));
    skin.set_row_hovered(framed(hovered, [ROW_EDGE; 4]));
    // The blood runs down the right.
    skin.set_alarm(framed(alarm, [ROW_EDGE, 54, ROW_EDGE, 40]));
    skin.set_id(id.into());
}

pub fn set_buttons(ui: &Launcher, kind: &str) {
    let (skin, kind) = (ui.global::<Skin>(), known(&BUTTONS, kind));
    let [button, hovered] = buttons(kind);
    skin.set_button(button);
    skin.set_button_hovered(hovered);
    skin.set_buttons(kind.into());
}

/// All there is to choose from: the looks and the buttons.
pub fn choices(ru: bool) -> (Vec<Look>, Vec<Look>) {
    let look = |&(id, r, e): &(&str, &str, &str), [picture, hovered]: [Image; 2]| Look {
        id: id.into(),
        name: if ru { r } else { e }.into(),
        picture,
        hovered,
    };
    let small = |id| shown(art(&format!("small_{id}")));
    let looks = LOOKS.iter().map(|l| look(l, [small(l.0), Image::default()]));
    (looks.collect(), BUTTONS.iter().map(|b| look(b, buttons(b.0))).collect())
}

pub fn load(ui: &Launcher) {
    let skin = ui.global::<Skin>();
    skin.set_plate(cut("barber_textbox", 8));
    skin.set_input(cut("text_input_300x40_default", 10));
    skin.set_input_selected(cut("text_input_300x40_selected", 10));
    skin.set_option(cut("button_steel", 9));
    skin.set_option_hovered(cut("button_steel_hovered", 9));
    skin.set_option_down(cut("button_pressed", 9));
    skin.set_slider(cut("slider_button", 4));
    skin.set_wood(shown(planks(&art("dialog_background_01"))));
    skin.set_icon(shown(decoded(ICON)));
    skin.set_left(shown(art("arrow_left")));
    skin.set_right(shown(art("arrow_right")));
}

/// Before any window: Slint keeps the font it found for a text till the first frame.
pub fn load_fonts() {
    let mut fonts = fontique_012::shared_collection();
    for (_, font) in FONTS {
        fonts.register_fonts(fontique_012::fontique::Blob::new(Arc::new(font)), None);
    }
}
