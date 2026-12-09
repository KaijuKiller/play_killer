//! Mods installed from archives or folders into a game's folder, with clean undo.
//!
//! Each game has a store at `<data>/mods/<game id>/`:
//! - `mods.json`: the installed mods in load order (a later mod wins a file several provide),
//!   the folder they're installed into, and which files in it play_killer manages;
//! - `<mod id>/files/`: each mod's unpacked files, so it can be switched off and on again;
//! - `backup/`: the game's own files that mods replaced, put back when no mod provides them.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Archive types the file picker offers. `.rar` is listed only to explain that it isn't
/// supported.
pub const ARCHIVE_EXTS: &[&str] = &[
    ".zip", ".7z", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar", ".rar",
];

/// Folder names that are usually part of the game's own layout, so an archive's single top
/// folder with one of these names is kept rather than skipped.
const GAME_FOLDERS: &[&str] = &[
    "data",
    "bin",
    "binaries",
    "bepinex",
    "plugins",
    "mods",
    "scripts",
    "textures",
    "meshes",
    "interface",
    "sound",
    "music",
    "skse",
    "f4se",
    "x64",
    "win64",
    "content",
    "engine",
    "paks",
    "reshade-shaders",
    "dlls",
    "archive",
    "r6",
    "red4ext",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModFile {
    /// Relative to the mod's `files/` folder in the store.
    pub src: PathBuf,
    /// Relative to the folder mods are installed into.
    pub dst: PathBuf,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mod {
    pub id: String,
    pub name: String,
    /// File name of the archive or folder it came from.
    pub source: String,
    pub installed: u64,
    pub enabled: bool,
    pub files: Vec<ModFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModList {
    /// The folder mods are installed into (set by the first install).
    pub root: Option<PathBuf>,
    /// Load order: later mods win.
    pub mods: Vec<Mod>,
    /// Paths under `root` currently written by a mod.
    pub managed: BTreeSet<PathBuf>,
}

impl ModList {
    /// How many of mod `i`'s files a later enabled mod replaces.
    pub fn overridden(&self, i: usize) -> usize {
        let Some(m) = self.mods.get(i) else { return 0 };
        let later: BTreeSet<&Path> = self.mods[i + 1..]
            .iter()
            .filter(|m| m.enabled)
            .flat_map(|m| m.files.iter().map(|f| f.dst.as_path()))
            .collect();
        m.files
            .iter()
            .filter(|f| later.contains(f.dst.as_path()))
            .count()
    }
}

/// A mod unpacked into the store, waiting for the user to confirm the install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub id: String,
    pub name: String,
    pub source: String,
    /// Number of files.
    pub files: usize,
    /// Top-level entries (folders end with `/`), sorted.
    pub top: Vec<String>,
    /// The archive's only top-level entry, when it is a folder.
    pub wrapper: Option<String>,
    /// What's inside `wrapper` (like `top`).
    pub inside: Vec<String>,
    /// Skip `wrapper` unless the user says otherwise.
    pub strip_default: bool,
    /// The mod has a FOMOD installer (options a mod manager would ask about).
    pub fomod: bool,
}

pub struct Store {
    pub dir: PathBuf,
    pub list: ModList,
}

/// What an install did, for the message afterwards.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub files: usize,
    /// Game files backed up and replaced.
    pub replaced: usize,
    /// Files another installed mod also provides (this one wins).
    pub conflicts: usize,
}

/// A safe relative path from an archive entry name: `\` and `/` both separate, and absolute
/// paths, drive letters and `..` are refused (None).
pub fn safe_rel(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::new();
    for (i, part) in name.split('/').enumerate() {
        match part {
            "" | "." => continue,
            ".." => return None,
            p if i == 0 && p.len() == 2 && p.ends_with(':') => return None,
            p => out.push(p),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// A readable mod name from an archive or folder name. Nexus downloads look like
/// `Some_Mod-12604-5-2-1573148373.zip`: the mod id, version and timestamp are cut off.
pub fn mod_name(source: &str) -> String {
    let lower = source.to_lowercase();
    let mut stem = source.to_string();
    for ext in ARCHIVE_EXTS {
        if lower.ends_with(ext) {
            stem.truncate(source.len() - ext.len());
            break;
        }
    }
    let parts: Vec<&str> = stem.split('-').collect();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if parts.len() >= 3 && parts.last().is_some_and(|l| digits(l) && l.len() >= 9) {
        if let Some(i) = (1..parts.len()).find(|&i| digits(parts[i]) && parts[i].len() >= 2) {
            stem = parts[..i].join("-");
        }
    }
    let name = stem.replace('_', " ").trim().to_string();
    if name.is_empty() {
        "Mod".into()
    } else {
        name
    }
}

fn exists_ci(dir: &Path, name: &str) -> Option<String> {
    fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        n.eq_ignore_ascii_case(name).then_some(n)
    })
}

/// Files under `dir`, as paths relative to it, sorted.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() {
                if let Ok(rel) = p.strip_prefix(dir) {
                    out.push(rel.to_path_buf());
                }
            }
        }
    }
    out.sort();
    out
}

/// The entries of `dir` (folders end with `/`), sorted ignoring case.
fn list_top(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                format!("{}/", n)
            } else {
                n
            }
        })
        .collect();
    v.sort_by_key(|t| t.to_lowercase());
    v
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    for rel in walk(from) {
        let dst = to.join(&rel);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(from.join(&rel), &dst)
            .with_context(|| format!("copying {}", from.join(&rel).display()))?;
    }
    Ok(())
}

/// Moves a file, copying when it crosses file systems.
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p)?;
    }
    if fs::rename(from, to).is_err() {
        fs::copy(from, to).with_context(|| format!("copying {}", from.display()))?;
        fs::remove_file(from)?;
    }
    Ok(())
}

fn write_entry(dest: &Path, rel: &Path, reader: &mut dyn Read) -> Result<()> {
    let path = dest.join(rel);
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let mut f = fs::File::create(&path).with_context(|| format!("creating {}", path.display()))?;
    std::io::copy(reader, &mut f)?;
    Ok(())
}

/// Unpacks a supported archive into `dest`.
pub fn extract(archive: &Path, dest: &Path) -> Result<()> {
    let lower = archive.to_string_lossy().to_lowercase();
    fs::create_dir_all(dest)?;
    if lower.ends_with(".rar") {
        bail!("RAR archives aren't supported. Unpack it with a file manager (or `unrar x`), then use \"Install mod from a folder…\".");
    } else if lower.ends_with(".zip") {
        let f = fs::File::open(archive)?;
        let mut zip = zip::ZipArchive::new(f).context("not a readable zip archive")?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name()?.into_owned();
            let Some(rel) = safe_rel(&name) else { continue };
            write_entry(dest, &rel, &mut entry)?;
        }
    } else if lower.ends_with(".7z") {
        sevenz_rust2::decompress_file_with_extract_fn(archive, dest, |entry, reader, _| {
            if !entry.is_directory() {
                if let Some(rel) = safe_rel(entry.name()) {
                    write_entry(dest, &rel, reader).map_err(|e| {
                        sevenz_rust2::Error::from(std::io::Error::other(e.to_string()))
                    })?;
                }
            }
            Ok(true)
        })
        .map_err(|e| anyhow!("couldn't unpack the 7z archive: {}", e))?;
    } else if [".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar"]
        .iter()
        .any(|e| lower.ends_with(e))
    {
        let f = fs::File::open(archive)?;
        let reader: Box<dyn Read> = if lower.ends_with(".gz") || lower.ends_with(".tgz") {
            Box::new(flate2::read::GzDecoder::new(f))
        } else if lower.ends_with(".xz") || lower.ends_with(".txz") {
            Box::new(xz2::read::XzDecoder::new(f))
        } else {
            Box::new(f)
        };
        let mut tar = tar::Archive::new(reader);
        for entry in tar.entries()? {
            let mut entry = entry?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let name = entry.path()?.to_string_lossy().into_owned();
            let Some(rel) = safe_rel(&name) else { continue };
            write_entry(dest, &rel, &mut entry)?;
        }
    } else {
        bail!("play_killer can install .zip, .7z, .tar.gz and .tar.xz mods");
    }
    Ok(())
}

impl Store {
    /// The store of one game (`<data>/mods/<game id>`).
    pub fn open(dir: PathBuf) -> Store {
        let list = fs::read_to_string(dir.join("mods.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Store { dir, list }
    }

    pub fn save(&self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("mods.json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(&self.list)?)?;
        fs::rename(tmp, self.dir.join("mods.json"))?;
        Ok(())
    }

    fn files_dir(&self, id: &str) -> PathBuf {
        self.dir.join(id).join("files")
    }

    /// Unpacks an archive (or copies a folder) into the store and describes it. `root` is the
    /// folder it would be installed into.
    pub fn stage(&self, src: &Path, root: &Path) -> Result<Staged> {
        let id = crate::library::new_id();
        let files = self.files_dir(&id);
        let res = if src.is_dir() {
            copy_dir(src, &files)
        } else {
            extract(src, &files)
        };
        if let Err(e) = res {
            let _ = fs::remove_dir_all(self.dir.join(&id));
            return Err(e);
        }
        let all = walk(&files);
        if all.is_empty() {
            let _ = fs::remove_dir_all(self.dir.join(&id));
            bail!("{} has no files in it", src.display());
        }
        let top = list_top(&files);
        let wrapper = match top.as_slice() {
            [only] if only.ends_with('/') => Some(only.trim_end_matches('/').to_string()),
            _ => None,
        };
        let strip_default = wrapper.as_deref().is_some_and(|w| {
            exists_ci(root, w).is_none() && !GAME_FOLDERS.contains(&w.to_lowercase().as_str())
        });
        let inner = match &wrapper {
            Some(w) => files.join(w),
            None => files.clone(),
        };
        let inside = if wrapper.is_some() {
            list_top(&inner)
        } else {
            vec![]
        };
        let fomod = exists_ci(&files, "fomod").is_some() || exists_ci(&inner, "fomod").is_some();
        let source = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mod".into());
        Ok(Staged {
            id,
            name: mod_name(&source),
            files: all.len(),
            source,
            top,
            wrapper,
            inside,
            strip_default,
            fomod,
        })
    }

    /// Throws away a staged mod that wasn't installed.
    pub fn discard(&self, id: &str) {
        if !self.list.mods.iter().any(|m| m.id == id) {
            let _ = fs::remove_dir_all(self.dir.join(id));
        }
    }

    /// Where a mod's file goes: each folder matched case-insensitively against what the game
    /// folder and the other mods already have (Windows games don't care about case, Linux does).
    fn resolve(&self, root: &Path, rel: &Path) -> PathBuf {
        let mut known: HashMap<String, PathBuf> = HashMap::new();
        for m in &self.list.mods {
            for f in &m.files {
                let mut acc = PathBuf::new();
                for c in f.dst.parent().into_iter().flat_map(Path::components) {
                    acc.push(c);
                    known
                        .entry(acc.to_string_lossy().to_lowercase())
                        .or_insert_with(|| acc.clone());
                }
            }
        }
        let comps: Vec<Component> = rel.components().collect();
        let mut out = PathBuf::new();
        for (i, c) in comps.iter().enumerate() {
            let name = c.as_os_str().to_string_lossy().into_owned();
            let last = i + 1 == comps.len();
            let mut next = out.join(&name);
            if let Some(actual) = exists_ci(&root.join(&out), &name) {
                next = out.join(actual);
            } else if !last {
                if let Some(k) = known.get(&next.to_string_lossy().to_lowercase()) {
                    next = k.clone();
                }
            }
            out = next;
        }
        out
    }

    /// Installs a staged mod (enabled, last in the load order). `strip` skips the archive's
    /// single top folder.
    pub fn install(&mut self, st: &Staged, name: &str, strip: bool, root: &Path) -> Result<Report> {
        let in_use = !self.list.mods.is_empty() || !self.list.managed.is_empty();
        match &self.list.root {
            Some(r) if r != root && in_use => bail!(
                "This game's mods are installed into {}; remove them before using another folder",
                r.display()
            ),
            _ => self.list.root = Some(root.to_path_buf()),
        }
        let files = self.files_dir(&st.id);
        let base = match (&st.wrapper, strip) {
            (Some(w), true) => PathBuf::from(w),
            _ => PathBuf::new(),
        };
        let mut planned: Vec<ModFile> = Vec::new();
        for rel in walk(&files.join(&base)) {
            let dst = self.resolve(root, &rel);
            planned.push(ModFile {
                src: base.join(&rel),
                dst,
            });
        }
        let others: BTreeSet<&Path> = self
            .list
            .mods
            .iter()
            .filter(|m| m.enabled)
            .flat_map(|m| m.files.iter().map(|f| f.dst.as_path()))
            .collect();
        let report = Report {
            files: planned.len(),
            replaced: planned
                .iter()
                .filter(|f| !self.list.managed.contains(&f.dst) && root.join(&f.dst).exists())
                .count(),
            conflicts: planned
                .iter()
                .filter(|f| others.contains(f.dst.as_path()))
                .count(),
        };
        let paths: Vec<PathBuf> = planned.iter().map(|f| f.dst.clone()).collect();
        self.list.mods.push(Mod {
            id: st.id.clone(),
            name: name.to_string(),
            source: st.source.clone(),
            installed: crate::library::now(),
            enabled: true,
            files: planned,
        });
        let res = self.redeploy(&paths);
        self.save()?;
        res.map(|_| report)
    }

    pub fn set_enabled(&mut self, i: usize, on: bool) -> Result<()> {
        let m = self
            .list
            .mods
            .get_mut(i)
            .ok_or_else(|| anyhow!("no such mod"))?;
        m.enabled = on;
        let paths: Vec<PathBuf> = m.files.iter().map(|f| f.dst.clone()).collect();
        let res = self.redeploy(&paths);
        self.save()?;
        res
    }

    /// Uninstalls mod `i`: its files leave the game folder (the game's own come back) and its
    /// copy in the store is deleted.
    pub fn remove(&mut self, i: usize) -> Result<Mod> {
        if i >= self.list.mods.len() {
            bail!("no such mod");
        }
        let m = self.list.mods.remove(i);
        let paths: Vec<PathBuf> = m.files.iter().map(|f| f.dst.clone()).collect();
        let res = self.redeploy(&paths);
        self.save()?;
        res?;
        let _ = fs::remove_dir_all(self.dir.join(&m.id));
        Ok(m)
    }

    /// Moves mod `i` one place earlier (`up`) or later in the load order.
    pub fn move_mod(&mut self, i: usize, up: bool) -> Result<usize> {
        let n = self.list.mods.len();
        let j = match (up, i) {
            (true, 0) => return Ok(0),
            (true, i) => i - 1,
            (false, i) if i + 1 >= n => return Ok(i),
            (false, i) => i + 1,
        };
        self.list.mods.swap(i, j);
        let paths: Vec<PathBuf> = [i, j]
            .iter()
            .flat_map(|&k| self.list.mods[k].files.iter().map(|f| f.dst.clone()))
            .collect();
        let res = self.redeploy(&paths);
        self.save()?;
        res.map(|_| j)
    }

    pub fn rename(&mut self, i: usize, name: &str) -> Result<()> {
        if let Some(m) = self.list.mods.get_mut(i) {
            m.name = name.to_string();
        }
        self.save()
    }

    /// Makes each path under the root hold what it should: the last enabled mod's file, or the
    /// game's own file (from the backup), or nothing.
    fn redeploy(&mut self, paths: &[PathBuf]) -> Result<()> {
        let root = self
            .list
            .root
            .clone()
            .ok_or_else(|| anyhow!("no mod folder set"))?;
        let mut winner: HashMap<&Path, (&str, &Path)> = HashMap::new();
        for m in self.list.mods.iter().filter(|m| m.enabled) {
            for f in &m.files {
                winner.insert(&f.dst, (&m.id, &f.src));
            }
        }
        let backup = self.dir.join("backup");
        let mut errors = Vec::new();
        let mut managed = self.list.managed.clone();
        let unique: BTreeSet<&PathBuf> = paths.iter().collect();
        for p in unique {
            let target = root.join(p);
            let res: Result<()> = (|| {
                match winner.get(p.as_path()) {
                    Some((id, src)) => {
                        let exists = fs::symlink_metadata(&target).is_ok();
                        if !managed.contains(p) && exists {
                            move_file(&target, &backup.join(p))?;
                        } else if exists {
                            fs::remove_file(&target)?;
                        }
                        if let Some(d) = target.parent() {
                            fs::create_dir_all(d)?;
                        }
                        fs::copy(self.dir.join(id).join("files").join(src), &target)
                            .with_context(|| format!("writing {}", target.display()))?;
                        managed.insert(p.clone());
                    }
                    None if managed.contains(p) => {
                        match fs::remove_file(&target) {
                            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                                return Err(e.into())
                            }
                            _ => {}
                        }
                        let saved = backup.join(p);
                        if saved.exists() {
                            move_file(&saved, &target)?;
                            prune_empty(&backup, saved.parent());
                        } else {
                            prune_empty(&root, target.parent());
                        }
                        managed.remove(p);
                    }
                    None => {}
                }
                Ok(())
            })();
            if let Err(e) = res {
                errors.push(format!("{}: {:#}", p.display(), e));
            }
        }
        self.list.managed = managed;
        if errors.is_empty() {
            Ok(())
        } else {
            bail!(
                "{} file(s) couldn't be changed:\n{}",
                errors.len(),
                errors
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
    }
}

/// Removes empty folders from `dir` upwards, stopping at `stop`.
fn prune_empty(stop: &Path, dir: Option<&Path>) {
    let mut d = dir.map(Path::to_path_buf);
    while let Some(cur) = d {
        if cur == stop || !cur.starts_with(stop) || fs::remove_dir(&cur).is_err() {
            break;
        }
        d = cur.parent().map(Path::to_path_buf);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pk-mods-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn zip_of(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap_or_else(|_| "<missing>".into())
    }

    #[test]
    fn paths_and_names() {
        assert_eq!(safe_rel("a\\b/./c.txt"), Some(PathBuf::from("a/b/c.txt")));
        assert_eq!(safe_rel("../evil"), None);
        assert_eq!(safe_rel("/etc/passwd"), None);
        assert_eq!(safe_rel("C:/x"), None);
        assert_eq!(safe_rel("./"), None);
        assert_eq!(
            mod_name("SkyUI_5_2_SE-12604-5-2SE-1573148373.7z"),
            "SkyUI 5 2 SE"
        );
        assert_eq!(mod_name("Better-Lights.zip"), "Better-Lights");
        assert_eq!(mod_name("plain_folder"), "plain folder");
    }

    #[test]
    fn install_conflicts_and_undo() {
        let t = tmp("store");
        let game = t.join("game");
        fs::create_dir_all(game.join("Data")).unwrap();
        fs::write(game.join("Data/orig.txt"), "original").unwrap();
        fs::write(game.join("Game.exe"), "MZ").unwrap();
        let mut store = Store::open(t.join("store"));

        // Mod A: a zip with a wrapper folder, lower-case "data", and an unsafe entry.
        let a = t.join("Mod_A-123-1-0-1700000000.zip");
        zip_of(
            &a,
            &[
                ("ModA/data/orig.txt", "from A"),
                ("ModA/data/new.txt", "new from A"),
                ("../evil.txt", "nope"),
            ],
        );
        let st = store.stage(&a, &game).unwrap();
        assert_eq!(st.name, "Mod A");
        assert_eq!(st.wrapper.as_deref(), Some("ModA"));
        assert!(st.strip_default && !st.fomod);
        assert_eq!(st.files, 2);
        assert!(!t.join("evil.txt").exists());
        let r = store.install(&st, &st.name, true, &game).unwrap();
        assert_eq!(
            r,
            Report {
                files: 2,
                replaced: 1,
                conflicts: 0
            }
        );
        assert_eq!(read(&game.join("Data/orig.txt")), "from A");
        assert_eq!(read(&game.join("Data/new.txt")), "new from A");
        assert!(
            !game.join("data").exists(),
            "matched the existing Data folder"
        );

        // Mod B: a folder that also has new.txt; installed later, so it wins.
        let b = t.join("ModB");
        fs::create_dir_all(b.join("DATA")).unwrap();
        fs::write(b.join("DATA/new.txt"), "from B").unwrap();
        let st = store.stage(&b, &game).unwrap();
        assert_eq!(st.wrapper.as_deref(), Some("DATA"));
        assert!(!st.strip_default, "Data is part of the game");
        let r = store.install(&st, "B", false, &game).unwrap();
        assert_eq!(r.conflicts, 1);
        assert_eq!(read(&game.join("Data/new.txt")), "from B");
        assert_eq!(store.list.overridden(0), 1);

        // Order and switching off.
        assert_eq!(store.move_mod(1, true).unwrap(), 0);
        assert_eq!(read(&game.join("Data/new.txt")), "new from A");
        store.move_mod(0, false).unwrap();
        assert_eq!(read(&game.join("Data/new.txt")), "from B");
        store.set_enabled(1, false).unwrap();
        assert_eq!(read(&game.join("Data/new.txt")), "new from A");
        store.set_enabled(0, false).unwrap();
        assert_eq!(read(&game.join("Data/orig.txt")), "original");
        assert!(!game.join("Data/new.txt").exists());
        store.set_enabled(0, true).unwrap();
        assert_eq!(read(&game.join("Data/orig.txt")), "from A");

        // Saved and reloaded, then removed: the game is as it was.
        let mut store = Store::open(t.join("store"));
        assert_eq!(store.list.mods.len(), 2);
        let removed = store.remove(0).unwrap();
        assert_eq!(removed.name, "Mod A");
        assert!(!t.join("store").join(&removed.id).exists());
        store.remove(0).unwrap();
        assert_eq!(read(&game.join("Data/orig.txt")), "original");
        assert!(!game.join("Data/new.txt").exists());
        assert!(store.list.managed.is_empty());
        let mut left: Vec<_> = walk(&game);
        left.sort();
        assert_eq!(
            left,
            vec![PathBuf::from("Data/orig.txt"), PathBuf::from("Game.exe")]
        );
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn archive_types() {
        let t = tmp("types");
        // tar.gz through the same path rules
        let tgz = t.join("m.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(
                fs::File::create(&tgz).unwrap(),
                flate2::Compression::fast(),
            );
            let mut tb = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.set_size(2);
            h.set_mode(0o644);
            h.set_cksum();
            tb.append_data(&mut h, "fomod/info.xml", &b"hi"[..])
                .unwrap();
            tb.into_inner().unwrap().finish().unwrap();
        }
        let store = Store::open(t.join("store"));
        let st = store.stage(&tgz, &t).unwrap();
        assert!(st.fomod);
        store.discard(&st.id);
        assert!(!t.join("store").join(&st.id).exists());
        // .rar is explained, not attempted
        fs::write(t.join("m.rar"), "Rar!").unwrap();
        let e = store.stage(&t.join("m.rar"), &t).unwrap_err().to_string();
        assert!(e.contains("RAR"), "{e}");
        // 7z, when the 7z tool is around to make one
        if let Some(seven) = crate::runners::which("7z") {
            // a real executable at maximum compression: 7-Zip uses its BCJ2 filter then
            fs::create_dir_all(t.join("src/Mod7")).unwrap();
            let body = fs::read("/bin/ls")
                .or_else(|_| fs::read(std::env::current_exe().unwrap()))
                .unwrap();
            fs::write(t.join("src/Mod7/plugin.dll"), &body).unwrap();
            let out = t.join("m.7z");
            let ok = std::process::Command::new(seven)
                .args(["a", "-bd", "-y", "-mx=9"])
                .arg(&out)
                .arg("Mod7")
                .current_dir(t.join("src"))
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap()
                .success();
            if ok {
                let st = store.stage(&out, &t).unwrap();
                assert_eq!(st.top, vec!["Mod7/".to_string()]);
                assert_eq!(st.files, 1);
                let got = fs::read(t.join("store").join(&st.id).join("files/Mod7/plugin.dll"));
                assert!(got.unwrap() == body, "7z content differs");
            }
        }
        let _ = fs::remove_dir_all(&t);
    }
}
