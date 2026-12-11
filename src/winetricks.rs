//! The winetricks script built into play_killer, so installing runtimes works without a
//! separate winetricks package. It's an unmodified release from
//! <https://github.com/Winetricks/winetricks> (`vendor/winetricks/`, updated with
//! `scripts/update-winetricks.sh`), written to the data folder the first time it's needed.
//! A system winetricks that's newer than the built-in one is used instead.

use crate::distro::Pkg;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The built-in winetricks script.
pub const SCRIPT: &[u8] = include_bytes!("../vendor/winetricks/winetricks");

/// The release date winetricks records in its `WINETRICKS_VERSION=YYYYMMDD` line.
pub fn version_of(script: &[u8]) -> Option<u32> {
    let head = &script[..script.len().min(16 * 1024)];
    String::from_utf8_lossy(head).lines().find_map(|l| {
        let v = l.trim().strip_prefix("WINETRICKS_VERSION=")?;
        let v = v.trim_matches(|c| c == '"' || c == '\'');
        (v.len() == 8).then(|| v.parse().ok()).flatten()
    })
}

/// The built-in winetricks's version.
pub fn bundled_version() -> u32 {
    version_of(SCRIPT).unwrap_or(0)
}

/// The version of the winetricks script at `path`, if it says.
fn version_at(path: &Path) -> Option<u32> {
    let mut head = vec![0; 16 * 1024];
    let n = io::Read::read(&mut fs::File::open(path).ok()?, &mut head).ok()?;
    head.truncate(n);
    version_of(&head)
}

/// Writes the built-in winetricks into `dir` (once per version) and returns its path.
/// Older copies in `dir` are removed.
pub fn ensure(dir: &Path) -> io::Result<PathBuf> {
    let name = format!("winetricks-{}", bundled_version());
    let path = dir.join(&name);
    let current = fs::metadata(&path).is_ok_and(|m| m.len() == SCRIPT.len() as u64)
        && fs::read(&path).is_ok_and(|b| b == SCRIPT);
    if !current {
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{}.tmp", name));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(SCRIPT)?;
            f.sync_all()?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(&tmp, &path)?;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if n.starts_with("winetricks-") && n != name {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    Ok(path)
}

/// The winetricks to run: `system` (one on PATH) if it's newer than the built-in one,
/// otherwise the built-in one, written into `dir`.
pub fn choose(system: Option<PathBuf>, dir: &Path) -> io::Result<PathBuf> {
    if let Some(sys) = system {
        if version_at(&sys).is_some_and(|v| v > bundled_version()) {
            return Ok(sys);
        }
    }
    ensure(dir)
}

/// Programs winetricks refuses to run without that `has` says are missing: cabextract
/// (most runtimes come as .cab files) and a downloader.
pub fn missing_helpers(has: impl Fn(&str) -> bool) -> Vec<Pkg> {
    let mut v = Vec::new();
    if !has("cabextract") {
        v.push(Pkg::Cabextract);
    }
    if !["wget", "aria2c", "curl"].iter().any(|c| has(c)) {
        v.push(Pkg::Curl);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pk-wt-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn built_in_script_is_a_winetricks_release() {
        assert!(SCRIPT.starts_with(b"#!/bin/sh"));
        assert!(bundled_version() >= 20260125);
        assert_eq!(
            version_of(b"#!/bin/sh\nWINETRICKS_VERSION=20240105\n"),
            Some(20240105)
        );
        assert_eq!(
            version_of(b"#!/bin/sh\nWINETRICKS_VERSION=\"20240105\"\n"),
            Some(20240105)
        );
        assert_eq!(version_of(b"#!/bin/sh\necho hi\n"), None);
        assert_eq!(version_of(b"WINETRICKS_VERSION=1.2\n"), None);
    }

    #[test]
    fn ensure_writes_an_executable_copy_once_and_removes_old_ones() {
        let d = tmpdir("ensure");
        fs::write(d.join("winetricks-20200101"), "old").unwrap();
        let p = ensure(&d).unwrap();
        assert_eq!(fs::read(&p).unwrap(), SCRIPT);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
        assert!(!d.join("winetricks-20200101").exists());
        // A damaged copy is replaced.
        fs::write(&p, "broken").unwrap();
        assert_eq!(fs::read(ensure(&d).unwrap()).unwrap(), SCRIPT);
        let names: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1, "{:?}", names);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn newer_system_winetricks_wins_older_one_doesnt() {
        let d = tmpdir("choose");
        let sys = d.join("system-winetricks");
        fs::write(&sys, "#!/bin/sh\nWINETRICKS_VERSION=99991231\n").unwrap();
        assert_eq!(choose(Some(sys.clone()), &d.join("bin")).unwrap(), sys);
        fs::write(&sys, "#!/bin/sh\nWINETRICKS_VERSION=20200101\n").unwrap();
        let p = choose(Some(sys.clone()), &d.join("bin")).unwrap();
        assert_ne!(p, sys);
        assert_eq!(fs::read(&p).unwrap(), SCRIPT);
        assert_eq!(
            fs::read(choose(None, &d.join("bin")).unwrap()).unwrap(),
            SCRIPT
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn helpers_winetricks_needs() {
        assert!(missing_helpers(|c| ["cabextract", "curl"].contains(&c)).is_empty());
        assert!(missing_helpers(|c| ["cabextract", "wget"].contains(&c)).is_empty());
        assert_eq!(missing_helpers(|c| c == "curl"), vec![Pkg::Cabextract]);
        assert_eq!(missing_helpers(|c| c == "cabextract"), vec![Pkg::Curl]);
        assert_eq!(missing_helpers(|_| false), vec![Pkg::Cabextract, Pkg::Curl]);
    }
}
