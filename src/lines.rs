//! What stands in the window on almost one line is meant to stand on one.
use crate::*;
use i_slint_backend_testing::{ElementHandle, ElementQuery, init_no_event_loop};
use slint::{LogicalSize, ModelRc, VecModel};

/// So close and not on one line is a mistake, further is another column.
const NEAR: f32 = 24.0;

fn model<T: Clone + 'static>(all: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(all))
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
    ui.set_notices(model(vec![notice("Do", ""), notice("Do it otherwise", "Don't")]));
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
    ui.set_parts(model(vec![part.clone(), part]));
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
        for width in [900.0, 1100.0, 1536.0, 1920.0] {
            ui.window().set_size(LogicalSize::new(width, 900.0));
            // Buttons of the catalog's cards lie on pictures, not by the edge of the section.
            for (id, view, ends) in [
                ("home", "HomeView", ["Button", "Field"]),
                ("mods", "ModsView", ["Button", "Field"]),
                ("catalog", "CatalogView", ["CardView", "Field"]),
                ("russian", "RussianView", ["Button", "Field"]),
            ] {
                ui.set_section(id.into());
                let section = ElementQuery::from_root(&ui).match_inherits(view).find_first();
                let section = section.unwrap();
                let right = |(e, name): (ElementHandle, String)| {
                    (e.absolute_position().x + e.size().width, name)
                };
                let left = |(e, name): (ElementHandle, String)| (e.absolute_position().x, name);
                let ends = of(&section, &ends).into_iter().map(right);
                let starts = of(&section, &["ArtView", "Heading"]).into_iter().map(left);
                let all = near(ends.collect()).into_iter().chain(near(starts.collect()));
                found.extend(all.map(|told| format!("{id}, {look}, {width}: {told}")));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}
