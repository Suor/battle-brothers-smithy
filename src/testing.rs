//! What tests share.
#[path = "temp.rs"]
mod temp;

use crate::catalog::Catalog;
use sha2::{Digest, Sha256};
pub use temp::Temp;

pub fn sha(text: &str) -> String {
    crate::source::hex(Sha256::new_with_prefix(text))
}

/// The text of a mod's zip of that version.
pub fn body(id: &str, version: &str) -> String {
    format!("{id} {version}")
}

/// A mod for `catalog`: `reqs` and `conflicts` are "id>=1 other".
pub fn entry(id: &str, version: &str, category: &str, reqs: &str, conflicts: &str) -> String {
    let specs = |text: &str, tail: &str| {
        let one = |s: &str| {
            let at = s.find(['<', '>', '=', '!', '~']).unwrap_or(s.len());
            format!("[\"{}\", \"{}\"{tail}]", &s[..at], &s[at..])
        };
        text.split_whitespace().map(one).collect::<Vec<_>>().join(", ")
    };
    let (body, part) = (body(id, version), id.ends_with("_part"));
    format!(
        r#"{{"id": "{id}", "name": "{id}", "version": "{version}", "build": null,
        "category": "{category}", "part": {part}, "broken": null, "author": "", "summary": "",
        "description": [], "ru": null, "images": [], "reqs": [{}], "conflicts": [{}],
        "dlc": [], "links": {{}},
        "file": {{"name": "{id}-{version}.zip", "sha256": "{}", "size": {}}}}}"#,
        specs(reqs, ""),
        specs(conflicts, ", \"why\""),
        sha(&body),
        body.len(),
    )
}

/// The texts of catalog.json and known.json, where `old` are ids and versions out of the catalog.
pub fn texts(entries: &[String], old: &[(&str, &str)]) -> [String; 2] {
    let catalog = format!(r#"{{"mods": [{}], "names": {{}}}}"#, entries.join(","));
    let mods = serde_json::from_str::<serde_json::Value>(&catalog).unwrap();
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    let ours = mods["mods"].as_array().unwrap().iter();
    let ours = ours.map(|m| (text(&m["id"]), text(&m["version"])));
    let old = old.iter().map(|(id, v)| (id.to_string(), v.to_string()));
    let known = old.chain(ours).map(|(id, v)| {
        format!(r#""{}": ["{id}", "{v}", null]"#, sha(&body(&id, &v)))
    });
    [catalog, format!("{{{}}}", known.collect::<Vec<_>>().join(","))]
}

pub fn catalog(entries: &[String], old: &[(&str, &str)]) -> Catalog {
    let [catalog, known] = texts(entries, old);
    Catalog::parse(catalog.as_bytes(), known.as_bytes()).unwrap()
}
