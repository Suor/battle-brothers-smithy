//! The desktop's menu entry: only by it Wayland's taskbar knows the program's icon.
use crate::{home, skin, update};
use std::fs;

const ID: &str = "bbm-launcher";

/// Before any window is made.
pub fn name_windows() {
    let _ = slint::set_xdg_app_id(ID);
}

pub fn tell(name: &str, name_ru: &str) {
    // Next to the program's own dir
    let path = home::default_dir().with_file_name("applications").join(format!("{ID}.desktop"));
    let icon = home::default_dir().with_file_name("icons").join(format!("{ID}.png"));
    if fs::read(&icon).ok().as_deref() != Some(skin::ICON) {
        let _ = home::write(&icon, skin::ICON);
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName={name}: Battle Brothers mods\n\
         Name[ru]={name_ru}: моды Battle Brothers\n\
         Keywords=launcher;mods;camp;smithy;bb;bbm;battle;battle brothers;mod manager;\
         лаунчер;моды;кузница;кузня;кузнец;браток;\nExec=\"{}\"\nIcon={}\n\
         Categories=Game;\nStartupWMClass={ID}\n",
        update::exe().display(),
        icon.display()
    );
    if fs::read_to_string(&path).ok().as_ref() != Some(&entry) {
        let _ = home::write(&path, entry.as_bytes());
    }
}
