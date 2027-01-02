//! What stands in the window on almost one line is meant to stand on one.
use crate::*;
use i_slint_backend_testing::{ElementHandle, ElementQuery, init_no_event_loop};
use slint::{LogicalSize, ModelRc, VecModel};

/// So close and not on one line is a mistake, further is another column.
const NEAR: f32 = 24.0;
/// As `Gap` in theme.slint.
const GAPS: [f32; 4] = [4.0, 8.0, 16.0, 24.0];

fn model<T: Clone + 'static>(all: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(all))
}

/// Of a mod in the worst case: a long name, two buttons, a warning and pictures.
fn page() -> Page {
    let shot = Shot { width: 400.0, height: 300.0, ..Default::default() };
    let row = ShotRow { shots: model(vec![0, 1]), shape: 8.0 / 3.0 };
    let block = |kind: &str| Block { kind: kind.into(), plain: "It".into(), ..Default::default() };
    let mark = |text: &str| Mark { good: true, text: text.into(), id: "".into() };
    Page {
        name: "The Best Swordmasters (Reconsidered)".into(),
        original: "Elite".into(),
        summary: "What it does".into(),
        authors: model(vec!["someone".into()]),
        act: Act::There,
        version: "3.0.1".into(),
        marks: model(vec![mark("In Russian"), mark("Reforged")]),
        blocks: model(vec![block("h"), block("p"), block("li")]),
        changes: model(vec![block("h"), block("li")]),
        shots: model(vec![shot.clone(), shot]),
        side_rows: model(vec![row.clone()]),
        wide_rows: model(vec![row]),
        nexus: "nexus".into(),
        github: "github".into(),
        held: HeldBack {
            id: "mod".into(),
            text: "It is in English, the one in Russian is older.".into(),
            button: "To Russian".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn filled() -> Launcher {
    let ui = Launcher::new().unwrap();
    let change = Block { kind: "li".into(), plain: "Changed".into(), ..Default::default() };
    let update = Update {
        name: "A mod".into(),
        versions: "1 → 2".into(),
        act: Act::Update,
        changes: model(vec![change]),
        ..Default::default()
    };
    ui.set_updates(model(vec![update.clone(), update]));
    let notice = |button: &str, other: &str| Notice {
        title: "Something".into(),
        text: "To do".into(),
        button: button.into(),
        other: other.into(),
        ..Default::default()
    };
    let short = Notice { text: "".into(), ..notice("Do", "") };
    ui.set_notices(model(vec![notice("Do", ""), notice("Do it otherwise", "Don't"), short]));
    ui.set_summary(model(vec!["Game 1.5".into()]));
    let owned = |act, switch: &str| Owned {
        id: "mod".into(),
        name: "A mod".into(),
        version: "1".into(),
        newer: "2".into(),
        switch: switch.into(),
        act,
        ..Default::default()
    };
    let all = vec![owned(Act::Update, ""), owned(Act::There, "To English")];
    // Enough for the slider to be there.
    ui.set_owned(model(all.into_iter().cycle().take(40).collect()));
    ui.set_switch_all("All to English".into());
    let tab = |id: &str| Tab { id: id.into(), name: id.into(), ..Default::default() };
    ui.set_tabs(model(vec![tab("all"), tab("content")]));
    ui.set_orders(model(vec![tab("popular"), tab("updated")]));
    ui.set_bases(model(vec![tab("Vanilla"), tab("Legends")]));
    let card = Card { name: "A mod".into(), act: Act::Install, ..Default::default() };
    let row = Row { cards: model(vec![card.clone(), card]) };
    ui.set_rows(model(vec![row; 20]));
    let part = Part { name: "Texts".into(), button: "Install".into(), ..Default::default() };
    ui.set_parts(model(vec![part.clone(), part.clone()]));
    ui.set_page(page());
    ui.set_dev(true);
    ui.set_engine(part);
    ui.set_settings_games(model(vec!["/game".into()]));
    ui.set_settings_kept("/kept".into());
    ui.set_settings_build("Build 1".into());
    let (looks, kinds) = skin::choices(false);
    ui.set_settings_looks(model(looks));
    ui.set_settings_kinds(model(kinds));
    ui
}

/// The places that are near each other but differ, with what stands there.
fn near(mut places: Vec<(f32, String)>) -> Vec<String> {
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    let is_near = |pair: &&[(f32, String)]| (0.6..=NEAR).contains(&(pair[1].0 - pair[0].0));
    let told = |pair: &[(f32, String)]| {
        format!("{} at {} and {} at {}", pair[0].1, pair[0].0, pair[1].1, pair[1].0)
    };
    places.windows(2).filter(is_near).map(told).collect()
}

struct Place {
    name: String,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl Place {
    fn new((e, name): (ElementHandle, String)) -> Place {
        let (at, size) = (e.absolute_position(), e.size());
        let (right, bottom) = (at.x + size.width, at.y + size.height);
        Place { name, left: at.x, right, top: at.y, bottom }
    }

    fn told(&self) -> String {
        format!("{} at {},{}", self.name, self.left, self.top)
    }
}

fn is_same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

/// Those side by side that have neither the top, the middle nor the bottom on one line.
fn askew(places: &[Place]) -> Vec<String> {
    let mut found = vec![];
    for (i, a) in places.iter().enumerate() {
        for b in &places[i + 1..] {
            let is_beside = (a.right <= b.left || b.right <= a.left)
                && a.top.max(b.top) < a.bottom.min(b.bottom);
            let is_even = is_same(a.top, b.top)
                || is_same(a.bottom, b.bottom)
                || is_same(a.top + a.bottom, b.top + b.bottom);
            if is_beside && !is_even {
                found.push(format!("{} is askew with {}", a.told(), b.told()));
            }
        }
    }
    found
}

/// Those one right under another with a gap that is not of the scale.
fn odd_gaps(places: &[Place]) -> Vec<String> {
    let mut found = vec![];
    for a in places {
        let under = |b: &&Place| is_same(a.left, b.left) && b.top >= a.bottom - 0.6;
        let Some(b) = places.iter().filter(under).min_by(|b, c| b.top.total_cmp(&c.top)) else {
            continue;
        };
        let gap = b.top - a.bottom;
        if gap < NEAR && !GAPS.iter().any(|g| is_same(gap, *g)) {
            found.push(format!("{gap} between {} and {}", a.told(), b.told()));
        }
    }
    found
}

fn sticking_out(places: &[Place], section: &ElementHandle) -> Vec<String> {
    let end = section.absolute_position().x + section.size().width;
    let out = places.iter().filter(|p| p.right > end + 0.6);
    out.map(|p| format!("{} ends at {}, out of {end}", p.told(), p.right)).collect()
}

fn of(section: &ElementHandle, types: &[&str]) -> Vec<(ElementHandle, String)> {
    let mut found = vec![];
    for name in types {
        let all = section.query_descendants().match_inherits(*name).find_all();
        found.extend(all.into_iter().map(|e| (e, name.to_string())));
    }
    found
}

#[test]
fn edges_are_on_the_same_lines() {
    init_no_event_loop();
    skin::load_fonts();
    let ui = filled();
    let mut found = vec![];
    for look in ["parchment", "wood"] {
        ui.global::<Skin>().set_id(look.into());
        for width in [900.0, 1100.0, 1200.0, 1536.0, 1920.0] {
            ui.window().set_size(LogicalSize::new(width, 900.0));
            // Buttons of the catalog's cards lie on pictures, not by the edge of the section.
            for (id, view, ends) in [
                ("home", "HomeView", ["Button", "Field"]),
                ("mods", "ModsView", ["Button", "Field"]),
                ("catalog", "CatalogView", ["CardView", "Field"]),
                ("russian", "RussianView", ["Button", "Field"]),
                ("settings", "SettingsView", ["Field", "PartView"]),
                ("streams", "StreamsView", ["Framed", "Framed"]),
                ("page", "PageView", ["PageButtons", "ShotsView"]),
            ] {
                ui.set_section(id.into());
                ui.set_page_open(id == "page");
                let section = ElementQuery::from_root(&ui).match_inherits(view).find_first();
                let section = section.unwrap();
                let right = |(e, name): (ElementHandle, String)| {
                    (e.absolute_position().x + e.size().width, name)
                };
                let left = |(e, name): (ElementHandle, String)| (e.absolute_position().x, name);
                let ends = of(&section, &ends).into_iter().map(right);
                // The banner of a page goes from edge to edge.
                let starts = ["Heading", "ArtView"];
                let starts = if id == "page" { &starts[..1] } else { &starts[..] };
                let starts = of(&section, starts).into_iter().map(left);
                let boxes = |types: &[&str]| -> Vec<Place> {
                    of(&section, types).into_iter().map(Place::new).collect()
                };
                let cards = boxes(&["Framed"]);
                let is_low = |c: &&Place| c.bottom - c.top < 2.0 * skin::ROW_EDGE as f32;
                let low = cards.iter().filter(is_low).map(|c| format!("{} is too low", c.told()));
                let low: Vec<_> = low.collect();
                let all = near(ends.collect())
                    .into_iter()
                    .chain(near(starts.collect()))
                    .chain(askew(&boxes(&["Button", "Field", "InstalledView"])))
                    .chain(odd_gaps(&boxes(&["Framed", "Field"])))
                    .chain(sticking_out(&boxes(&["Button", "Text", "Framed"]), &section))
                    .chain(low);
                found.extend(all.map(|told| format!("{id}, {look}, {width}: {told}")));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}
