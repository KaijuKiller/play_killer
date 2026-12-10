//! Save games: where each game keeps them, finding them after a session, and zip backups.
//!
//! A game's save locations are the folders (or files) the user added, the ones found by
//! comparing the Wine prefix before and after playing, and, for emulators play_killer knows,
//! the emulator's own save, memory card and save state folders.
//!
//! A backup is one zip: `manifest.json` lists the locations, and each location's files sit
//! under `<n>/` (its position in the manifest). Restoring first backs up what's there now.

use crate::library::{Game, SaveHow, SaveLoc};
use crate::native;
use crate::runners::RunnerKind;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

enum Base {
    Config,
    Data,
}

/// An emulator's save folders: (emulator key, label, base, path under the base).
const PRESETS: &[(&str, &str, Base, &str)] = &[
    (
        "dolphin",
        "GameCube memory cards & saves",
        Base::Data,
        "dolphin-emu/GC",
    ),
    ("dolphin", "Wii saves (NAND)", Base::Data, "dolphin-emu/Wii"),
    (
        "dolphin",
        "Save states",
        Base::Data,
        "dolphin-emu/StateSaves",
    ),
    (
        "duckstation",
        "Memory cards",
        Base::Data,
        "duckstation/memcards",
    ),
    (
        "duckstation",
        "Save states",
        Base::Data,
        "duckstation/savestates",
    ),
    ("ppsspp", "Saves", Base::Config, "ppsspp/PSP/SAVEDATA"),
    (
        "ppsspp",
        "Save states",
        Base::Config,
        "ppsspp/PSP/PPSSPP_STATE",
    ),
    ("flycast", "VMU saves & save states", Base::Data, "flycast"),
    ("pcsx2", "Memory cards", Base::Config, "PCSX2/memcards"),
    ("pcsx2", "Save states", Base::Config, "PCSX2/sstates"),
    (
        "rpcs3",
        "Saves",
        Base::Config,
        "rpcs3/dev_hdd0/home/00000001/savedata",
    ),
    ("cemu", "Saves", Base::Data, "Cemu/mlc01/usr/save"),
    ("ryujinx", "Saves", Base::Config, "Ryujinx/bis/user/save"),
    (
        "xemu",
        "hard drive & settings (holds the saves)",
        Base::Data,
        "xemu/xemu",
    ),
    ("azahar", "Saves (SD card)", Base::Data, "azahar-emu/sdmc"),
    ("azahar", "Save states", Base::Data, "azahar-emu/states"),
    ("retroarch", "Saves", Base::Config, "retroarch/saves"),
    ("retroarch", "Save states", Base::Config, "retroarch/states"),
];

/// Where an emulator keeps its files: inside its Flatpak sandbox, or the usual XDG folders.
fn base_dir(g: &Game, base: &Base) -> Option<PathBuf> {
    if let Some(id) = native::flatpak_id(&g.exe, &g.args) {
        let app = dirs::home_dir()?.join(".var/app").join(id);
        return Some(app.join(match base {
            Base::Config => "config",
            Base::Data => "data",
        }));
    }
    match base {
        Base::Config => dirs::config_dir(),
        Base::Data => dirs::data_dir(),
    }
}

/// The save locations of the emulator `g` starts, if it's one play_killer knows.
pub fn presets(g: &Game) -> Vec<SaveLoc> {
    if g.runner_kind != RunnerKind::Native {
        return vec![];
    }
    let Some(emu) = native::which_emulator(&g.exe, &g.args) else {
        return vec![];
    };
    PRESETS
        .iter()
        .filter(|p| p.0 == emu.key)
        .filter_map(|(_, label, base, rel)| {
            Some(SaveLoc {
                path: base_dir(g, base)?.join(rel),
                label: format!("{} {}", emu.name, label),
                how: SaveHow::Preset,
            })
        })
        .collect()
}

/// Every save location of a game: its own, then the emulator presets it hasn't hidden.
pub fn locations(g: &Game) -> Vec<SaveLoc> {
    let mut v = g.saves.clone();
    for p in presets(g) {
        if !g.saves_hidden.contains(&p.path) && !v.iter().any(|l| l.path == p.path) {
            v.push(p);
        }
    }
    v
}

/// Files, total size and newest change of a save location.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub files: usize,
    pub bytes: u64,
    pub newest: Option<u64>,
}

fn mtime(md: &fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn stats(p: &Path) -> Stats {
    let mut s = Stats::default();
    let files = if p.is_file() {
        vec![p.to_path_buf()]
    } else {
        crate::mods::walk(p)
            .into_iter()
            .map(|r| p.join(r))
            .collect()
    };
    for f in files {
        if let Ok(md) = fs::metadata(&f) {
            s.files += 1;
            s.bytes += md.len();
            s.newest = s.newest.max(Some(mtime(&md)));
        }
    }
    s
}

pub fn stats_all(locs: &[SaveLoc]) -> Stats {
    locs.iter()
        .map(|l| stats(&l.path))
        .fold(Stats::default(), |a, b| Stats {
            files: a.files + b.files,
            bytes: a.bytes + b.bytes,
            newest: a.newest.max(b.newest),
        })
}

// ------------------------------------------------------------------ finding PC saves

/// The Windows user folders inside a game's prefix (`drive_c/users/<name>`, not Public).
pub fn user_roots(g: &Game) -> Vec<PathBuf> {
    if g.runner_kind == RunnerKind::Native {
        return vec![];
    }
    let users = crate::runners::drive_c(g.runner_kind, &g.prefix).join("users");
    let mut v: Vec<PathBuf> = fs::read_dir(users)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name() != "Public" && e.path().is_dir())
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Folders under a Windows user folder where games keep saves, and how many folder levels
/// below each one a game's own folder is (LocalLow is `<company>/<game>`). Longest first.
const SAVE_ROOTS: &[(&str, usize)] = &[
    ("Documents/My Games", 1),
    ("AppData/LocalLow", 2),
    ("AppData/Local", 1),
    ("AppData/Roaming", 1),
    ("Saved Games", 1),
    ("Documents", 1),
];

/// Folders that change during play but don't hold saves.
const NOISE: &[&str] = &[
    "temp",
    "tmp",
    "microsoft",
    "cache",
    "caches",
    "d3dscache",
    "shadercache",
    "nvidia",
    "nvidia corporation",
    "amd",
    "dxvk",
    "vkd3d-proton",
    "crashdumps",
    "crashreports",
    "crash reports",
    "webcache",
    "inetcache",
    "openwith",
    "wine",
    "steam",
    "unity",
    "logs",
];

const NOISE_EXTS: &[&str] = &["log", "tmp", "dmp", "lock", "etl"];

/// Every file's (modified time, size) under the save folders of the user roots.
pub type Snapshot = HashMap<PathBuf, (u64, u64)>;

pub fn snapshot(roots: &[PathBuf]) -> Snapshot {
    let mut snap = Snapshot::new();
    for root in roots {
        let mut stack: Vec<PathBuf> = ["Documents", "Saved Games", "AppData"]
            .iter()
            .map(|d| root.join(d))
            .collect();
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).into_iter().flatten().flatten() {
                let Ok(ft) = e.file_type() else { continue };
                let name = e.file_name().to_string_lossy().to_lowercase();
                if ft.is_dir() {
                    if !NOISE.contains(&name.as_str()) {
                        stack.push(e.path());
                    }
                } else if ft.is_file() {
                    if let Ok(md) = e.metadata() {
                        snap.insert(e.path(), (mtime(&md), md.len()));
                    }
                }
            }
        }
    }
    snap
}

/// The game folders whose files changed between two snapshots, e.g.
/// `…/Documents/My Games/Some Game`.
pub fn found(roots: &[PathBuf], before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for (p, v) in after {
        if before.get(p) == Some(v) {
            continue;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if NOISE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some(root) = roots.iter().find(|r| p.starts_with(r)) else {
            continue;
        };
        let rel = p.strip_prefix(root).unwrap_or(p);
        let comps: Vec<_> = rel.components().collect();
        for (base, depth) in SAVE_ROOTS {
            let n = Path::new(base).components().count();
            if !rel.starts_with(base) {
                continue;
            }
            // The game's folder, which must be a folder (not the changed file itself).
            if comps.len() > n + depth {
                let dir: PathBuf = comps[..n + depth].iter().collect();
                let full = root.join(dir);
                if !out.contains(&full) {
                    out.push(full);
                }
            }
            break;
        }
    }
    out.sort();
    out
}

/// A short name for a found save folder: "Documents/My Games/Some Game" → "Some Game".
pub fn found_label(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

// ------------------------------------------------------------------ backups

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    game: String,
    created: u64,
    kind: String,
    locations: Vec<ManifestLoc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManifestLoc {
    path: PathBuf,
    label: String,
    file: bool,
}

/// One backup zip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    pub time: u64,
    /// "manual", "auto" or "before-restore".
    pub kind: String,
    pub bytes: u64,
}

impl Backup {
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "auto" => "after playing",
            "before-restore" => "before a restore",
            _ => "backed up by hand",
        }
    }
}

/// The folder holding a game's backups, under `base` (the backups folder).
pub fn backups_dir(base: &Path, g: &Game) -> PathBuf {
    match shared_set(g) {
        Some(s) => base.join(s.dir),
        None => base.join(format!("{}-{}", crate::library::slug(&g.name), g.id)),
    }
}

/// The backups every entry of one emulator shares, since they all save to its memory cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedSet {
    /// Folder name under the backups folder, e.g. `emulator-duckstation-flatpak`.
    pub dir: String,
    /// "DuckStation" or "DuckStation (Flatpak)".
    pub name: String,
}

/// An emulator's entries share one set of backups (a Flatpak and an installed copy of one
/// emulator save to different folders, so each has its own). Emulators without a shared save
/// folder (saves next to each game) don't.
pub fn shared_set(g: &Game) -> Option<SharedSet> {
    if g.runner_kind != RunnerKind::Native {
        return None;
    }
    let emu =
        native::which_emulator(&g.exe, &g.args).filter(|e| PRESETS.iter().any(|p| p.0 == e.key))?;
    let flatpak = native::flatpak_id(&g.exe, &g.args).is_some();
    Some(SharedSet {
        dir: format!(
            "emulator-{}{}",
            emu.key,
            if flatpak { "-flatpak" } else { "" }
        ),
        name: format!("{}{}", emu.name, if flatpak { " (Flatpak)" } else { "" }),
    })
}

/// A game's backups, newest first.
pub fn list(dir: &Path) -> Vec<Backup> {
    let mut v: Vec<Backup> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".zip")?;
            // <unix time>-<kind>.zip
            let (t, kind) = stem.split_once('-')?;
            Some(Backup {
                time: t.parse().ok()?,
                kind: kind.to_string(),
                bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
                path: e.path(),
            })
        })
        .collect();
    v.sort_by(|a, b| b.time.cmp(&a.time).then(b.path.cmp(&a.path)));
    v
}

/// Zips the save locations that exist. Fails if there's nothing to back up.
pub fn backup(g: &Game, dir: &Path, kind: &str) -> Result<Backup> {
    let locs: Vec<SaveLoc> = locations(g)
        .into_iter()
        .filter(|l| l.path.exists())
        .collect();
    if locs.is_empty() || stats_all(&locs).files == 0 {
        bail!("{} has no saves to back up yet", g.name);
    }
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut time = crate::library::now();
    let mut path = dir.join(format!("{}-{}.zip", time, kind));
    while path.exists() {
        time += 1;
        path = dir.join(format!("{}-{}.zip", time, kind));
    }
    let tmp = path.with_extension("zip.part");
    let res = write_zip(g, &locs, &tmp, time, kind);
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, &path)?;
    Ok(Backup {
        bytes: fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
        path,
        time,
        kind: kind.to_string(),
    })
}

fn write_zip(g: &Game, locs: &[SaveLoc], to: &Path, time: u64, kind: &str) -> Result<()> {
    let mut z = zip::ZipWriter::new(fs::File::create(to)?);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    let manifest = Manifest {
        game: shared_set(g)
            .map(|s| s.name)
            .unwrap_or_else(|| g.name.clone()),
        created: time,
        kind: kind.to_string(),
        locations: locs
            .iter()
            .map(|l| ManifestLoc {
                path: l.path.clone(),
                label: l.label.clone(),
                file: l.path.is_file(),
            })
            .collect(),
    };
    z.start_file("manifest.json", opts)?;
    z.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
    for (i, l) in locs.iter().enumerate() {
        let files: Vec<(PathBuf, String)> = if l.path.is_file() {
            let name = l
                .path
                .file_name()
                .ok_or_else(|| anyhow!("bad path"))?
                .to_string_lossy()
                .into_owned();
            vec![(l.path.clone(), format!("{}/{}", i, name))]
        } else {
            crate::mods::walk(&l.path)
                .into_iter()
                .map(|r| {
                    let name = format!("{}/{}", i, r.to_string_lossy());
                    (l.path.join(r), name)
                })
                .collect()
        };
        for (src, name) in files {
            let mut f =
                fs::File::open(&src).with_context(|| format!("reading {}", src.display()))?;
            z.start_file(name, opts)?;
            std::io::copy(&mut f, &mut z)?;
        }
    }
    z.finish()?;
    Ok(())
}

/// Puts a backup's files back where they came from, after backing up what's there now.
/// Each location in the backup is replaced as a whole. Returns the safety backup, if one
/// was made.
pub fn restore(g: &Game, dir: &Path, b: &Path) -> Result<Option<Backup>> {
    let mut z = zip::ZipArchive::new(fs::File::open(b)?).context("reading the backup")?;
    let manifest: Manifest = {
        let mut s = String::new();
        z.by_name("manifest.json")
            .context("the backup has no manifest.json")?
            .read_to_string(&mut s)?;
        serde_json::from_str(&s)?
    };
    let safety = match backup(g, dir, "before-restore") {
        Ok(b) => Some(b),
        Err(_) if !manifest.locations.iter().any(|l| l.path.exists()) => None,
        Err(e) => return Err(e.context("backing up the current saves first")),
    };
    // A shared emulator backup may hold folders another of its entries added: only this
    // entry's locations are put back.
    let shared = shared_set(g).is_some();
    let mine: Vec<PathBuf> = locations(g).into_iter().map(|l| l.path).collect();
    let wanted: Vec<bool> = manifest
        .locations
        .iter()
        .map(|l| !shared || mine.contains(&l.path))
        .collect();
    // Clear each location, then write the backup's files.
    for (l, _) in manifest.locations.iter().zip(&wanted).filter(|(_, w)| **w) {
        if l.file {
            if l.path.is_dir() {
                bail!(
                    "{} is a folder now, but the backup has a file there",
                    l.path.display()
                );
            }
        } else if l.path.is_dir() {
            fs::remove_dir_all(&l.path)
                .with_context(|| format!("clearing {}", l.path.display()))?;
        } else if l.path.exists() {
            bail!(
                "{} is a file now, but the backup has a folder there",
                l.path.display()
            );
        }
        if !l.file {
            fs::create_dir_all(&l.path)?;
        }
    }
    for i in 0..z.len() {
        let mut entry = z.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name()?.into_owned();
        let Some((idx, rest)) = name.split_once('/') else {
            continue;
        };
        let Some(l) = idx
            .parse::<usize>()
            .ok()
            .filter(|n| wanted.get(*n) == Some(&true))
            .and_then(|n| manifest.locations.get(n))
        else {
            continue;
        };
        let target = if l.file {
            l.path.clone()
        } else {
            let rel = crate::mods::safe_rel(rest)
                .ok_or_else(|| anyhow!("unsafe path in backup: {}", name))?;
            l.path.join(rel)
        };
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?;
        }
        let mut out =
            fs::File::create(&target).with_context(|| format!("writing {}", target.display()))?;
        std::io::copy(&mut entry, &mut out)?;
    }
    Ok(safety)
}

/// Deletes automatic backups beyond the newest `keep`. Others are kept.
pub fn prune(dir: &Path, keep: usize) -> usize {
    let old: Vec<Backup> = list(dir)
        .into_iter()
        .filter(|b| b.kind == "auto" || b.kind == "before-restore")
        .skip(keep)
        .collect();
    old.iter()
        .filter(|b| fs::remove_file(&b.path).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pk-saves-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    #[test]
    fn emulator_presets() {
        let mut g = Game {
            runner_kind: RunnerKind::Native,
            exe: "flatpak".into(),
            args: "run net.pcsx2.PCSX2 -batch".into(),
            ..Default::default()
        };
        let p = presets(&g);
        assert_eq!(p.len(), 2);
        assert!(p[0]
            .path
            .ends_with(".var/app/net.pcsx2.PCSX2/config/PCSX2/memcards"));
        assert_eq!(p[0].label, "PCSX2 Memory cards");
        g.exe = "/usr/bin/duckstation-qt".into();
        g.args.clear();
        let p = presets(&g);
        assert!(p[0].path.ends_with("duckstation/memcards"));
        assert!(!p[0].path.to_string_lossy().contains(".var/app"));
        g.saves_hidden = vec![p[1].path.clone()];
        g.saves.push(SaveLoc {
            path: "/x".into(),
            label: "x".into(),
            how: SaveHow::Added,
        });
        let l = locations(&g);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].path, PathBuf::from("/x"));
        g.exe = "flatpak".into();
        g.args = "run io.github.ryubing.Ryujinx".into();
        g.saves_hidden.clear();
        let p = presets(&g);
        assert!(p[0]
            .path
            .ends_with(".var/app/io.github.ryubing.Ryujinx/config/Ryujinx/bis/user/save"));
        g.exe = "/usr/bin/retroarch".into();
        g.args = "-L snes9x".into();
        let p = presets(&g);
        assert_eq!(p.len(), 2);
        assert!(p[1].path.ends_with("retroarch/states"));
        g.exe = "/usr/bin/mgba-qt".into();
        assert!(presets(&g).is_empty());
        assert!(shared_set(&g).is_none());
        g.runner_kind = RunnerKind::Wine;
        assert!(presets(&g).is_empty());
    }

    #[test]
    fn finds_changed_save_folders() {
        let d = tmp("found");
        let g = Game {
            runner_kind: RunnerKind::Proton,
            prefix: d.join("pfx-root"),
            ..Default::default()
        };
        let user = d.join("pfx-root/pfx/drive_c/users/steamuser");
        fs::create_dir_all(d.join("pfx-root/pfx/drive_c/users/Public/Documents")).unwrap();
        write(&user.join("Documents/My Games/Old Game/save1.sav"), "a");
        let roots = user_roots(&g);
        assert_eq!(roots, vec![user.clone()]);
        let before = snapshot(&roots);
        write(
            &user.join("Documents/My Games/Old Game/save1.sav"),
            "changed",
        );
        write(&user.join("AppData/LocalLow/Studio/Game Two/slot.dat"), "x");
        write(&user.join("AppData/Local/Third/Saved/SaveGames/0.sav"), "x");
        write(&user.join("AppData/Local/Third/Saved/Logs/game.log"), "x");
        write(&user.join("AppData/Local/Temp/junk.bin"), "x");
        write(&user.join("AppData/Local/Microsoft/x.dat"), "x");
        write(&user.join("AppData/Roaming/Only.log"), "x");
        write(&user.join("Documents/loose.txt"), "x");
        write(&user.join("Saved Games/Fourth/profile/a.sav"), "x");
        let after = snapshot(&roots);
        let f = found(&roots, &before, &after);
        let rel: Vec<String> = f
            .iter()
            .map(|p| p.strip_prefix(&user).unwrap().display().to_string())
            .collect();
        assert_eq!(
            rel,
            vec![
                "AppData/Local/Third",
                "AppData/LocalLow/Studio/Game Two",
                "Documents/My Games/Old Game",
                "Saved Games/Fourth",
            ]
        );
        assert_eq!(found_label(&f[0]), "Third");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn emulator_entries_share_backups() {
        let d = std::env::temp_dir().join(format!("pk-shared-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (x, y) = (d.join("x"), d.join("y"));
        fs::create_dir_all(&x).unwrap();
        fs::create_dir_all(&y).unwrap();
        fs::write(x.join("a.sav"), "1").unwrap();
        fs::write(y.join("b.sav"), "1").unwrap();
        let entry = |id: &str, loc: &Path, rom: Option<&str>| Game {
            id: id.into(),
            name: id.into(),
            runner_kind: RunnerKind::Native,
            exe: "/usr/bin/duckstation-qt".into(),
            rom: rom.map(PathBuf::from),
            saves: vec![SaveLoc {
                path: loc.to_path_buf(),
                label: "l".into(),
                how: SaveHow::Added,
            }],
            ..Default::default()
        };
        let a = entry("a", &x, Some("/roms/a.chd"));
        let b = entry("b", &y, None);
        let base = d.join("backups");
        assert_eq!(backups_dir(&base, &a), base.join("emulator-duckstation"));
        assert_eq!(backups_dir(&base, &a), backups_dir(&base, &b));
        let flat = Game {
            exe: "flatpak".into(),
            args: "run org.duckstation.DuckStation".into(),
            ..a.clone()
        };
        assert_eq!(
            shared_set(&flat).map(|s| (s.dir, s.name)),
            Some((
                "emulator-duckstation-flatpak".into(),
                "DuckStation (Flatpak)".into()
            ))
        );
        let wine = Game {
            runner_kind: RunnerKind::Wine,
            ..a.clone()
        };
        assert!(shared_set(&wine).is_none());

        // A backup made through one entry, restored through another, leaves alone the
        // folder only the first one has.
        let dir = backups_dir(&base, &a);
        let bk = backup(&a, &dir, "manual").unwrap();
        fs::write(x.join("a.sav"), "2").unwrap();
        restore(&b, &dir, &bk.path).unwrap();
        assert_eq!(fs::read_to_string(x.join("a.sav")).unwrap(), "2");
        assert!(y.join("b.sav").exists());
        restore(&a, &dir, &bk.path).unwrap();
        assert_eq!(fs::read_to_string(x.join("a.sav")).unwrap(), "1");
        assert_eq!(list(&dir).len(), 3);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn backup_restore_and_prune() {
        let d = tmp("backup");
        let saves = d.join("saves");
        let card = d.join("card.mcd");
        write(&saves.join("slot1.sav"), "one");
        write(&saves.join("sub/slot2.sav"), "two");
        write(&card, "card-v1");
        let g = Game {
            id: "g1".into(),
            name: "Test Game".into(),
            saves: vec![
                SaveLoc {
                    path: saves.clone(),
                    label: "Saves".into(),
                    how: SaveHow::Added,
                },
                SaveLoc {
                    path: card.clone(),
                    label: "Card".into(),
                    how: SaveHow::Added,
                },
                SaveLoc {
                    path: d.join("not-yet"),
                    label: "Missing".into(),
                    how: SaveHow::Added,
                },
            ],
            ..Default::default()
        };
        assert_eq!(stats_all(&locations(&g)).files, 3);
        let dir = backups_dir(&d.join("backups"), &g);
        assert!(dir.ends_with("test-game-g1"));
        let b = backup(&g, &dir, "manual").unwrap();
        assert!(b.bytes > 0);

        // Play on: change, add and delete files, then restore.
        write(&saves.join("slot1.sav"), "one-later");
        write(&saves.join("slot3.sav"), "new");
        fs::remove_file(saves.join("sub/slot2.sav")).unwrap();
        write(&card, "card-v2");
        let safety = restore(&g, &dir, &b.path).unwrap().unwrap();
        assert_eq!(safety.kind, "before-restore");
        assert_eq!(fs::read_to_string(saves.join("slot1.sav")).unwrap(), "one");
        assert_eq!(
            fs::read_to_string(saves.join("sub/slot2.sav")).unwrap(),
            "two"
        );
        assert!(!saves.join("slot3.sav").exists());
        assert_eq!(fs::read_to_string(&card).unwrap(), "card-v1");

        // The safety backup brings the later state back.
        restore(&g, &dir, &safety.path).unwrap();
        assert_eq!(fs::read_to_string(saves.join("slot3.sav")).unwrap(), "new");
        assert_eq!(fs::read_to_string(&card).unwrap(), "card-v2");

        for _ in 0..4 {
            backup(&g, &dir, "auto").unwrap();
        }
        let all = list(&dir);
        assert_eq!(all.len(), 7);
        assert!(all.windows(2).all(|w| w[0].time >= w[1].time));
        assert_eq!(prune(&dir, 2), 4);
        let kinds: Vec<String> = list(&dir).into_iter().map(|b| b.kind).collect();
        assert_eq!(kinds.iter().filter(|k| *k == "manual").count(), 1);
        assert_eq!(kinds.len(), 3);

        let empty = Game {
            name: "Nothing".into(),
            ..Default::default()
        };
        assert!(backup(&empty, &dir, "manual").is_err());
        let _ = fs::remove_dir_all(d);
    }
}
