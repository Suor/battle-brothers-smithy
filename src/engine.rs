//! Programs apart from the launcher, in the developer's mode only: modern-bb-engine, which plays
//! the game in place of its own program, and streams, where two show each other their screens.
use crate::{failure::Failure, source::{Build, Source}};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const TOLD: &str = "build.json";
pub const ENGINE: &str = "engine";
pub const STREAM: &str = "stream";
/// Their dirs, and the builds in the catalog begin with the same.
pub const EXTRAS: [&str; 2] = [ENGINE, STREAM];

/// The one that is there.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Engine {
    pub version: String,
    pub sha256: String,
}

fn program(id: &str, home: &Path) -> PathBuf {
    let name = if id == ENGINE { "bb" } else { "smithy-stream" };
    home.join(id).join(format!("{name}{}", env::consts::EXE_SUFFIX))
}

/// By the name of a build in the catalog.
pub fn offered(id: &str, source: &Source) -> Result<Option<Build>, Failure> {
    source.build(&format!("{id}-{}", env::consts::OS))
}

pub fn there(id: &str, home: &Path) -> Option<Engine> {
    let told = fs::read(home.join(id).join(TOLD)).ok()?;
    serde_json::from_slice(&told).ok().filter(|_| program(id, home).is_file())
}

/// `go_on` hears how much has come.
pub fn put(
    id: &str,
    build: &Build,
    source: &Source,
    home: &Path,
    go_on: &dyn Fn(u64) -> bool,
) -> Result<(), Failure> {
    let [parts, new, old] = ["part", "new", "old"].map(|e| home.join(format!("{id}.{e}")));
    let come = Cell::new(0);
    let zip = source.file_to(&parts, &build.file, &|n| {
        come.set(come.get() + n);
        go_on(come.get())
    })?;
    for left in [&new, &old] {
        let _ = fs::remove_dir_all(left);
    }
    let bad = |_| Failure::BadFile(build.file.name.clone());
    let mut archive = zip::ZipArchive::new(fs::File::open(zip)?).map_err(bad)?;
    archive.extract(&new).map_err(|e| match e {
        zip::result::ZipError::Io(e) => e.into(),
        e => bad(e),
    })?;
    let told = Engine { version: build.version.clone(), sha256: build.file.sha256.clone() };
    fs::write(new.join(TOLD), serde_json::to_vec(&told).unwrap())?;
    let dir = home.join(id);
    if dir.exists() {
        // Fails on Windows while it runs, and nothing is changed then.
        fs::rename(&dir, &old)?;
    }
    fs::rename(&new, &dir)?;
    for left in [&old, &parts] {
        let _ = fs::remove_dir_all(left);
    }
    Ok(())
}

pub fn remove(id: &str, home: &Path) -> Result<(), Failure> {
    let old = home.join(format!("{id}.old"));
    let _ = fs::remove_dir_all(&old);
    fs::rename(home.join(id), &old)?;
    Ok(fs::remove_dir_all(old)?)
}

pub fn play(home: &Path, data: &Path) -> std::io::Result<()> {
    let mut engine = Command::new(program(ENGINE, home));
    engine.arg("--data").arg(data).current_dir(home.join(ENGINE));
    crate::game::start(engine)
}

pub fn open_stream(home: &Path) -> std::io::Result<()> {
    let mut stream = Command::new(program(STREAM, home));
    // Not in its own dir: Windows would keep that from being replaced.
    stream.arg("--home").arg(home).current_dir(home);
    crate::game::start(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Temp;
    use sha2::{Digest, Sha256};
    use std::io::Write;

    #[test]
    fn puts_and_removes() {
        let t = Temp::new();
        let name = format!("engine-{}.zip", env::consts::OS);
        let offer = |text: &str| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
            let mode = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            zip.start_file(format!("bb{}", env::consts::EXE_SUFFIX), mode).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
            let zip = zip.finish().unwrap().into_inner();
            let sha = crate::source::hex(Sha256::new_with_prefix(&zip));
            fs::create_dir_all(t.path("shop/launcher")).unwrap();
            fs::write(t.path("shop/launcher").join(&name), &zip).unwrap();
            let builds = format!(
                r#"{{"engine-{}": {{"name": "{name}", "sha256": "{sha}", "size": {},
                    "url": "launcher/{name}", "version": "{text}"}}}}"#,
                env::consts::OS,
                zip.len()
            );
            t.put("shop/launcher/builds.json", &builds);
            let source = Source::new(t.path("shop").to_str().unwrap(), &t.path("home"));
            (offered(ENGINE, &source).unwrap().unwrap(), source)
        };
        let home = t.path("home");
        assert_eq!(there(ENGINE, &home), None);
        for text in ["one", "two"] {
            let (build, source) = offer(text);
            assert_eq!(put(ENGINE, &build, &source, &home, &|_| true), Ok(()));
            assert_eq!(there(ENGINE, &home).map(|e| e.version), Some(text.into()));
            assert_eq!(fs::read_to_string(program(ENGINE, &home)).unwrap(), text);
            #[cfg(unix)]
            {
                let mode = std::os::unix::fs::PermissionsExt::mode(
                    &fs::metadata(program(ENGINE, &home)).unwrap().permissions(),
                );
                assert_eq!(mode & 0o777, 0o755);
            }
        }
        let (build, source) = offer("three");
        assert_eq!(put(ENGINE, &build, &source, &home, &|_| false), Err(Failure::Cancelled));
        assert_eq!(there(ENGINE, &home).map(|e| e.version), Some("two".into()));
        let _ = fs::remove_dir_all(home.join("engine.part"));
        assert_eq!(remove(ENGINE, &home), Ok(()));
        assert_eq!(t.files("home"), []);
    }
}
