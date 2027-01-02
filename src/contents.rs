//! What a zip says of itself: the mods it registers with the hooks.
use regex_lite::{Regex, escape};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read, path::Path};
use zip::ZipArchive;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Registered {
    pub id: String,
    /// "" when the code counts it.
    pub version: String,
    pub name: String,
    /// Ids of all the mods its zip has Rosetta's Russian for.
    pub russian: Vec<String>,
}

/// A script larger than this registers nothing.
const LARGEST: u64 = 4 << 20;
/// Modern Hooks registers these on behalf of the game.
const GAME: [&str; 2] = ["vanilla", "dlc"];

/// Reads only the list of files and the scripts run first; nothing of what isn't a zip.
pub fn read(path: &Path) -> Vec<Registered> {
    let Some(mut zip) = File::open(path).ok().and_then(|f| ZipArchive::new(f).ok()) else {
        return vec![];
    };
    let names = zip.file_names().filter_map(Result::ok);
    let names: Vec<_> = names.map(|n| (n.to_string(), n.replace('\\', "/"))).collect();
    let mut texts = |wanted: &dyn Fn(&str) -> bool| -> Vec<String> {
        let wanted = names.iter().filter(|(_, n)| n.ends_with(".nut") && wanted(n));
        wanted.filter_map(|(name, _)| text(&mut zip, name)).collect()
    };
    let is_first = |n: &str| n.contains("mods_preload/");
    let first = texts(&is_first);
    // Who translates other mods names scripts after them
    let for_rosetta = first.iter().any(|t| t.contains("mod_rosetta"));
    let russian = translated(&texts(&|n| for_rosetta || n.ends_with("ru.nut")), &first);
    let mark = |mut found: Vec<Registered>| {
        found.iter_mut().for_each(|r| r.russian = russian.clone());
        found
    };
    let found = registered(&first, &[]);
    if !first.iter().any(|t| REGISTER.iter().any(|r| t.contains(r)))
        || !found.is_empty() && found.iter().all(|r| !r.version.is_empty())
    {
        return mark(found);
    }
    // A table named in the registration may be made in another script.
    let near = |n: &str| n.contains("config/") || n.contains("hooks") || slashes(n) <= 2;
    mark(registered(&first, &texts(&|n| !is_first(n) && near(n))))
}

/// The time of the newest file inside, as DOS keeps it, 0 when it isn't a zip. The zip's own time
/// changes when it's copied or downloaded.
pub fn packed(path: &Path) -> u32 {
    let Some(mut zip) = File::open(path).ok().and_then(|f| ZipArchive::new(f).ok()) else {
        return 0;
    };
    let all = 0..zip.len();
    let times = all.filter_map(|i| zip.by_index_raw(i).ok()?.last_modified());
    times.map(|t| u32::from(t.datepart()) << 16 | u32::from(t.timepart())).max().unwrap_or(0)
}

/// What our builder calls the build, mod_a_0.5.0+2-abc1234: builds/ inside keeps that. "" for zips
/// of others.
pub fn built(path: &Path) -> String {
    let Some(zip) = File::open(path).ok().and_then(|f| ZipArchive::new(f).ok()) else {
        return String::new();
    };
    let names = zip.file_names().filter_map(Result::ok);
    let build = |n: &str| Some(n.strip_prefix("builds/")?.strip_suffix(".txt")?.to_string());
    names.filter_map(|n| build(&n)).max().unwrap_or_default()
}

const REGISTER: [&str; 3] = ["Hooks.register", "Hooks.__unverifiedRegister", "mods_registerMod"];

fn slashes(path: &str) -> usize {
    path.matches('/').count()
}

/// Without comments.
fn text(zip: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let file = zip.by_name(name).ok().filter(|f| f.size() <= LARGEST)?;
    let mut bytes = vec![];
    file.take(LARGEST).read_to_end(&mut bytes).ok()?;
    let comments = Regex::new(r"(?s)//[^\n]*|/\*.*?\*/").unwrap();
    Some(comments.replace_all(&String::from_utf8_lossy(&bytes), "").into_owned())
}

/// Ids of the mods these translate into Russian.
fn translated(texts: &[String], first: &[String]) -> Vec<String> {
    let of = Regex::new(r#"\bmod\s*=\s*\{\s*id\s*=\s*("?[\w.:]+"?)"#).unwrap();
    let is_russian = Regex::new(r#"\blang\s*=\s*"ru""#).unwrap();
    let texts = texts.iter().filter(|t| is_russian.is_match(t));
    texts.filter_map(|t| value(&of.captures(t)?[1], t, first)).collect()
}

/// `others`: where the tables named may be, besides.
fn registered(first: &[String], others: &[String]) -> Vec<Registered> {
    let call = Regex::new(r"(?:Hooks\.(?:register|__unverifiedRegister)|mods_registerMod)\s*\(");
    let is_id = Regex::new(r"^[\w.]+$").unwrap();
    let mut found: Vec<Registered> = vec![];
    for script in first {
        for m in call.as_ref().unwrap().find_iter(script) {
            let args = arguments(&script[m.end()..]);
            let value = |i: usize| {
                let expr = args.get(i)?;
                value(expr, script, &[]).or_else(|| value(expr, script, others))
            };
            let Some(id) = value(0).filter(|id| is_id.is_match(id)) else { continue };
            let (version, name) = (value(1).unwrap_or_default(), value(2).unwrap_or_default());
            if args.len() < 2 || GAME.contains(&id.as_str()) {
                continue;
            }
            match found.iter_mut().find(|r| r.id == id) {
                Some(r) if r.version.is_empty() => r.version = version,
                Some(_) => {}
                None => found.push(Registered { id, version, name, russian: vec![] }),
            }
        }
    }
    found
}

/// Of a call, by the text after its opening paren.
fn arguments(text: &str) -> Vec<&str> {
    let (mut depth, mut from, mut args) = (0, 0, vec![]);
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in text.char_indices() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = c == '\\' && !escaped;
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                args.push(text[from..i].trim());
                return args;
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                args.push(text[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    args
}

/// Which may be chosen by the hooks there are: `"Hooks" in getroottable() ? "1.4.1" : 1.41`.
const LITERAL: &str =
    r#"(?:"\w+"\s+in\s+getroottable\(\)\s*\?\s*)?("[^"]*"|\d+(?:\.\d+)*)"#;

/// Of a string, a number or of what a name or a field of a table is bound to.
fn value(expr: &str, script: &str, others: &[String]) -> Option<String> {
    let sum = Regex::new(r#"^(.+?)\s*\+\s*"(\w*)"$"#).unwrap();
    if let Some(m) = sum.captures(expr) {
        return Some(value(&m[1], script, others)? + &m[2]);
    }
    let literal = Regex::new(&format!("^{LITERAL}$")).unwrap();
    let bound = match literal.is_match(expr) {
        true => expr.to_string(),
        false => bound(expr.trim_start_matches("::"), script, others)?,
    };
    Some(match bound.strip_prefix('"') {
        Some(s) => s.trim_end_matches('"').to_string(),
        // As Squirrel prints numbers: 2.20 is 2.2.
        None => bound.parse::<f64>().map_or(bound, |n| n.to_string()),
    })
}

fn bound(name: &str, script: &str, others: &[String]) -> Option<String> {
    let find = |pattern: String, text: &str| {
        Regex::new(&pattern).unwrap().captures(text).map(|m| m[1].to_string())
    };
    let last = name.rsplit('.').next()?;
    if last.is_empty() || !last.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let field = escape(last);
    let table = name.split_once('.').filter(|(_, f)| *f == last).map(|(t, _)| t);
    if let Some(table) = table {
        let table = escape(table);
        let start = Regex::new(&format!(r"(?:::|\b){table}\s*(?:<-|=)\s*\{{")).unwrap();
        for text in std::iter::once(script).chain(others.iter().map(String::as_str)) {
            for m in start.find_iter(text) {
                let near: String = text[m.end()..].chars().take(3000).collect();
                if let Some(v) = find(format!(r"\b{field}\s*=\s*{LITERAL}"), &near) {
                    return Some(v);
                }
            }
            let set = format!(r"(?:::|\b){table}\.{field}\s*<-\s*{LITERAL}");
            if let Some(v) = find(set, text) {
                return Some(v);
            }
        }
    }
    let of_table = |t: &&String| table.is_some() && t.contains(&format!("::{name}"));
    let mut texts = std::iter::once(script).chain(others.iter().filter(of_table).map(|t| &t[..]));
    texts.find_map(|text| find(format!(r"\b{field}\s*(?:=|<-)\s*{LITERAL}"), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(first: &str, others: &[&str]) -> Vec<(String, String, String)> {
        let others: Vec<_> = others.iter().map(|s| s.to_string()).collect();
        let found = registered(&[first.to_string()], &others);
        found.into_iter().map(|r| (r.id, r.version, r.name)).collect()
    }

    fn expected(id: &str, version: &str, name: &str) -> Vec<(String, String, String)> {
        vec![(id.into(), version.into(), name.into())]
    }

    #[test]
    fn packed_is_the_newest_time_inside() {
        let dir = crate::testing::Temp::new();
        let path = dir.path("a.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, day) in [("a.nut", 24), ("b.nut", 27), ("c.nut", 25)] {
            let time = zip::DateTime::from_date_and_time(2026, 12, day, 9, 30, 0).unwrap();
            let options = zip::write::SimpleFileOptions::default().last_modified_time(time);
            zip.start_file(name, options).unwrap();
        }
        zip.finish().unwrap();
        // 7 bits of the year since 1980, 4 of the month, 5 of the day; 5 of hours, 6 of minutes.
        assert_eq!(packed(&path), (46 << 9 | 12 << 5 | 27) << 16 | 9 << 11 | 30 << 5);
        assert_eq!(packed(&dir.path("none.zip")), 0);
    }

    #[test]
    fn registrations() {
        let plain = r#"::Hooks.register("mod_a", "1.2.0-beta", "A, the \"first\" (new)");"#;
        assert_eq!(told(plain, &[])[0].1, "1.2.0-beta");
        let old = r#"::mods_registerMod("mod_old", 2.20, "Old one"); ::mods_queue(null, "x", 1);"#;
        assert_eq!(told(old, &[]), expected("mod_old", "2.2", "Old one"));
        let table = r#"::A <- {ID = "mod_a", Version = "3.1", Name = "Mod A"};
            ::A.MH <- ::Hooks.register(::A.ID, ::A.Version, ::A.Name);"#;
        assert_eq!(told(table, &[]), expected("mod_a", "3.1", "Mod A"));
        let far = r#"::Hooks.register(::M.ID, ::M.Version + "f", ::M.Name)"#;
        let config = r#"::M <- { ID = "mod_m", Name = "M", Version = "1.9.0" }"#;
        assert_eq!(told(far, &[config]), expected("mod_m", "1.9.0f", "M"));
        assert_eq!(told(far, &[]), []);
        let chosen = r#"
            local mod = {ID = "mod_a", Version = "Hooks" in getroottable() ? "1.4.1": 1.41}
            ::mods_registerMod(mod.ID, mod.Version);"#;
        assert_eq!(told(chosen, &[]), expected("mod_a", "1.4.1", ""));
        let std = "local version = 2.7; if (::std.version >= version) return;";
        let by_std = r#"::Hooks.register("stdlib", ::std.version, "stdlib")"#;
        let other = "::std.Packer <- {version = 3}";
        assert_eq!(told(by_std, &[other, std]), expected("stdlib", "2.7", "stdlib"));
        let counted = r#"::Hooks.register("mod_a", getVersion(), "A")"#;
        assert_eq!(told(counted, &[]), expected("mod_a", "", "A"));
        assert_eq!(told(r#"::Hooks.register("vanilla", "1.5", "Game")"#, &[]), []);
    }

    #[test]
    fn translated_by_rosetta() {
        let of = |id: &str, lang: &str| {
            let text = format!("local rosetta = {{\n mod = {{id = {id}, version = 1}}\n {lang}}}");
            translated(&[text], &[r#"::A <- {ID = "mod_a", Version = "3.1"}"#.into()])
        };
        assert_eq!(of("::A.ID", r#"lang = "ru""#), ["mod_a"]);
        assert_eq!(of(r#""mod_b""#, r#"lang = "ru""#), ["mod_b"]);
        assert_eq!(of("::A.ID", r#"lang = "de""#), [""; 0]);
    }

    #[test]
    fn translates_other_mods() {
        let dir = crate::testing::Temp::new();
        let told = |needs: &str| {
            let path = dir.path("a.zip");
            let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
            let first = format!(r#"::Hooks.register("mod_a", "1", "A").require("{needs}");"#);
            let pairs = r#"local rosetta = {mod = {id = "mod_b", version = "2"}, lang = "ru"}"#;
            for (name, text) in [("scripts/!mods_preload/a.nut", &first[..]), ("a/b.nut", pairs)] {
                zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            read(&path).remove(0).russian
        };
        assert_eq!(told("mod_rosetta >= 0.7.0"), ["mod_b"]);
        assert_eq!(told("mod_msu"), [""; 0]);
    }

    #[test]
    fn no_zip() {
        assert_eq!(read(Path::new("Cargo.toml")), []);
        assert_eq!(read(Path::new("/nowhere.zip")), []);
    }
}
