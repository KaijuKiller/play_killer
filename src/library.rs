//! The user's game / application library.

use crate::config::Paths;
use crate::runners::RunnerKind;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The Windows executable that is launched when pressing Play.
    pub exe: PathBuf,
    /// Extra command line arguments (shell-like quoting supported).
    pub args: String,
    /// Path of the runner (wine binary, or Proton directory).
    pub runner: PathBuf,
    pub runner_kind: RunnerKind,
    /// WINEPREFIX (Wine) or STEAM_COMPAT_DATA_PATH (Proton).
    pub prefix: PathBuf,
    pub icon: Option<PathBuf>,
    pub cover: Option<PathBuf>,
    pub added: u64,
    pub last_played: Option<u64>,
    pub playtime_secs: u64,
    /// Proton only: start the program directly (`runinprefix`) instead of through Proton's
    /// steam.exe helper. None = decide automatically.
    pub proton_direct: Option<bool>,
    /// The user's category labels this game is filed under (any number).
    pub categories: Vec<String>,
    /// Extra environment variables for every launch (Proton options page).
    pub env: Vec<EnvVar>,
    /// Wine DLL overrides (WINEDLLOVERRIDES) for every launch.
    pub dll_overrides: Vec<DllOverride>,
    /// Other programs started with the game's runner and prefix, shown as extra Play buttons
    /// (a mod loader, a script extender, a mod manager…).
    pub launch_options: Vec<LaunchOption>,
    /// Save folders (or files) added by hand or found after playing. Emulator presets aren't
    /// stored; see `saves::locations`.
    pub saves: Vec<SaveLoc>,
    /// Emulator preset save locations the user removed.
    pub saves_hidden: Vec<PathBuf>,
    /// Don't back up the saves automatically after each session.
    pub no_auto_backup: bool,
    /// For an emulator: the game file (disc image, ROM…) it starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rom: Option<PathBuf>,
    /// Left out of the library's lists (shown under "Hidden" only).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Gamescope, MangoHud and GameMode for this game.
    #[serde(skip_serializing_if = "is_default")]
    pub tools: crate::tools::Tools,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// A folder or file holding a game's saves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveLoc {
    pub path: PathBuf,
    pub label: String,
    pub how: SaveHow,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveHow {
    /// Added by the user.
    #[default]
    Added,
    /// Found by comparing the prefix before and after playing.
    Found,
    /// One of a known emulator's folders.
    Preset,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

/// Which copy of a DLL Wine loads: the one next to the game ("native", e.g. a mod loader)
/// or Wine's own ("builtin").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DllMode {
    /// The game's copy first, then Wine's (`n,b`). What mod loaders need.
    #[default]
    NativeBuiltin,
    /// Only the game's copy (`n`).
    Native,
    /// Wine's copy first, then the game's (`b,n`).
    BuiltinNative,
    /// Only Wine's copy (`b`).
    Builtin,
    /// Don't load the DLL at all.
    Disabled,
}

impl DllMode {
    pub const ALL: [DllMode; 5] = [
        DllMode::NativeBuiltin,
        DllMode::Native,
        DllMode::BuiltinNative,
        DllMode::Builtin,
        DllMode::Disabled,
    ];
    /// The value in WINEDLLOVERRIDES.
    pub fn code(self) -> &'static str {
        match self {
            DllMode::NativeBuiltin => "n,b",
            DllMode::Native => "n",
            DllMode::BuiltinNative => "b,n",
            DllMode::Builtin => "b",
            DllMode::Disabled => "",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            DllMode::NativeBuiltin => "game's copy, then Wine's",
            DllMode::Native => "game's copy only",
            DllMode::BuiltinNative => "Wine's copy, then the game's",
            DllMode::Builtin => "Wine's copy only",
            DllMode::Disabled => "disabled",
        }
    }
    pub fn next(self) -> DllMode {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DllOverride {
    /// DLL name without `.dll`, lower case.
    pub name: String,
    pub mode: DllMode,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchOption {
    pub name: String,
    pub exe: PathBuf,
    pub args: String,
}

/// Normalises a DLL name typed by the user: `DInput8.dll` → `dinput8`. None if it isn't a
/// plausible DLL name.
pub fn dll_name(s: &str) -> Option<String> {
    let s = s.trim().to_lowercase();
    let s = s.strip_suffix(".dll").unwrap_or(&s).to_string();
    let ok = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    ok.then_some(s)
}

/// True for a usable environment variable name.
pub fn env_key_ok(k: &str) -> bool {
    let mut c = k.chars();
    matches!(c.next(), Some(f) if f.is_ascii_alphabetic() || f == '_')
        && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Game {
    /// The game's DLL overrides as a WINEDLLOVERRIDES value (empty if none).
    pub fn dll_override_string(&self) -> String {
        self.dll_overrides
            .iter()
            .map(|o| format!("{}={}", o.name, o.mode.code()))
            .collect::<Vec<_>>()
            .join(";")
    }

    pub fn dll_override(&self, name: &str) -> Option<&DllOverride> {
        self.dll_overrides.iter().find(|o| o.name == name)
    }

    /// Sets (or with None, removes) the override for one DLL.
    pub fn set_dll_override(&mut self, name: &str, mode: Option<DllMode>) {
        match (self.dll_overrides.iter().position(|o| o.name == name), mode) {
            (Some(i), Some(m)) => self.dll_overrides[i].mode = m,
            (Some(i), None) => {
                self.dll_overrides.remove(i);
            }
            (None, Some(m)) => self.dll_overrides.push(DllOverride {
                name: name.to_string(),
                mode: m,
            }),
            (None, None) => {}
        }
    }
}

/// The library file's format. Raise it (and add a step to `migrate`) when a change needs old
/// files converted; fields that are only added don't need it.
pub const LIBRARY_VERSION: u32 = 1;

/// Automatic copies of the library kept in `config/backups`.
pub const LIBRARY_BACKUPS: usize = 10;

/// A loaded library, and what the user should be told about it.
pub struct Loaded {
    pub library: Library,
    pub note: Option<String>,
    /// Don't save: the file is from a newer version or couldn't be opened.
    pub read_only: bool,
}

impl Loaded {
    fn ok(library: Library) -> Loaded {
        Loaded {
            library,
            note: None,
            read_only: false,
        }
    }
}

fn backups_dir(paths: &Paths) -> PathBuf {
    paths.config.join("backups")
}

/// The library backups, newest first.
pub fn backups(paths: &Paths) -> Vec<PathBuf> {
    let mut v: Vec<(u64, PathBuf)> = fs::read_dir(backups_dir(paths))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let t = n
                .strip_prefix("library-")?
                .strip_suffix(".json")?
                .parse()
                .ok()?;
            Some((t, e.path()))
        })
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v.into_iter().map(|(_, p)| p).collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// The format version (0: files from before versions were recorded).
    pub version: u32,
    pub games: Vec<Game>,
    /// Category labels in the user's order. Every label a game uses is listed here.
    pub categories: Vec<String>,
}

impl Library {
    /// Reads the library. A missing file is an empty library. A file that can't be read is
    /// kept under another name and the newest backup is used instead; `Loaded::note` says so.
    pub fn load(paths: &Paths) -> Loaded {
        let file = paths.library_file();
        let text = match fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Loaded::ok(Library {
                    version: LIBRARY_VERSION,
                    ..Default::default()
                })
            }
            Err(e) => {
                // Unreadable (permissions…): don't touch it, and don't overwrite it later.
                return Loaded {
                    library: Library::default(),
                    note: Some(format!("{} couldn't be opened: {}. Fix its permissions and restart play_killer; nothing is saved until then.", file.display(), e)),
                    read_only: true,
                };
            }
        };
        match Library::parse(&text) {
            Ok(lib) if lib.version > LIBRARY_VERSION => Loaded {
                note: Some(format!(
                    "Your library was saved by a newer play_killer (library format {}, this one knows {}). It's shown, but nothing is saved, so the newer version's changes aren't lost. Update play_killer to change it.",
                    lib.version, LIBRARY_VERSION
                )),
                library: lib,
                read_only: true,
            },
            Ok(lib) => Loaded::ok(lib),
            Err(e) => {
                let kept = file.with_extension(format!("json.broken-{}", now()));
                let _ = fs::rename(&file, &kept);
                let backup = backups(paths)
                    .into_iter()
                    .find_map(|b| Some((Library::parse(&fs::read_to_string(&b).ok()?).ok()?, b)));
                let note = match &backup {
                    Some((_, b)) => format!(
                        "The library file couldn't be read ({}). It was kept as {}, and the backup {} was loaded instead.",
                        e,
                        kept.display(),
                        b.display()
                    ),
                    None => format!(
                        "The library file couldn't be read ({}), and there's no backup of it. It was kept as {}; play_killer starts with an empty library.",
                        e,
                        kept.display()
                    ),
                };
                let mut library = backup.map(|(l, _)| l).unwrap_or_default();
                library.version = library.version.max(LIBRARY_VERSION);
                Loaded {
                    library,
                    note: Some(note),
                    read_only: false,
                }
            }
        }
    }

    /// Parses a library file's text and brings it up to the current format.
    pub fn parse(text: &str) -> Result<Library> {
        let mut lib: Library = serde_json::from_str(text)?;
        lib.migrate();
        lib.sort();
        Ok(lib)
    }

    /// Converts a library from an older format, one version at a time.
    fn migrate(&mut self) {
        if self.version > LIBRARY_VERSION {
            return;
        }
        // 0 → 1: the version is recorded; nothing else changed.
        if self.version == 0 {
            self.version = 1;
        }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let tmp = paths.library_file().with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(tmp, paths.library_file())?;
        Ok(())
    }

    /// Copies the library file as it is now into the backups folder, keeping the newest
    /// `LIBRARY_BACKUPS`. Done before the first change of each session.
    pub fn backup(paths: &Paths) -> Result<()> {
        let file = paths.library_file();
        if !file.is_file() {
            return Ok(());
        }
        let dir = backups_dir(paths);
        fs::create_dir_all(&dir)?;
        let mut t = now();
        while dir.join(format!("library-{t}.json")).exists() {
            t += 1;
        }
        fs::copy(&file, dir.join(format!("library-{t}.json")))?;
        for old in backups(paths).into_iter().skip(LIBRARY_BACKUPS) {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }

    pub fn sort(&mut self) {
        self.games.sort_by_key(|g| g.name.to_lowercase());
        // keep the category list complete and free of duplicates
        let mut seen: Vec<String> = Vec::new();
        for c in self
            .categories
            .iter()
            .chain(self.games.iter().flat_map(|g| g.categories.iter()))
        {
            let c = c.trim();
            if !c.is_empty() && !seen.iter().any(|s| s.eq_ignore_ascii_case(c)) {
                seen.push(c.to_string());
            }
        }
        self.categories = seen;
    }

    /// Indexes of the games filed under `cat` (case-insensitive), in library order.
    pub fn in_category(&self, cat: &str) -> Vec<usize> {
        self.games
            .iter()
            .enumerate()
            .filter(|(_, g)| g.categories.iter().any(|c| c.eq_ignore_ascii_case(cat)))
            .map(|(i, _)| i)
            .collect()
    }

    /// Adds a category label (if new) and returns its canonical spelling.
    pub fn add_category(&mut self, name: &str) -> Option<String> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        if let Some(c) = self
            .categories
            .iter()
            .find(|c| c.eq_ignore_ascii_case(name))
        {
            return Some(c.clone());
        }
        self.categories.push(name.to_string());
        Some(name.to_string())
    }

    /// Renames a category everywhere. Renaming onto an existing label merges the two.
    pub fn rename_category(&mut self, old: &str, new: &str) {
        let new = new.trim();
        if new.is_empty() {
            return;
        }
        for g in &mut self.games {
            for c in &mut g.categories {
                if c.eq_ignore_ascii_case(old) {
                    *c = new.to_string();
                }
            }
            let mut seen: Vec<String> = Vec::new();
            g.categories.retain(|c| {
                let dup = seen.iter().any(|s| s.eq_ignore_ascii_case(c));
                seen.push(c.clone());
                !dup
            });
        }
        for c in &mut self.categories {
            if c.eq_ignore_ascii_case(old) {
                *c = new.to_string();
            }
        }
        self.sort();
    }

    /// Removes a category label; its games are kept.
    pub fn delete_category(&mut self, name: &str) {
        for g in &mut self.games {
            g.categories.retain(|c| !c.eq_ignore_ascii_case(name));
        }
        self.categories.retain(|c| !c.eq_ignore_ascii_case(name));
    }

    /// Moves a category one place up (-1) or down (+1) in the user's order.
    pub fn move_category(&mut self, name: &str, dir: i32) {
        if let Some(i) = self
            .categories
            .iter()
            .position(|c| c.eq_ignore_ascii_case(name))
        {
            let j = i as i32 + dir;
            if j >= 0 && (j as usize) < self.categories.len() {
                self.categories.swap(i, j as usize);
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Game> {
        self.games.iter_mut().find(|g| g.id == id)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn new_id() -> String {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}", n)
}

/// Filesystem-friendly version of a name.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() {
        "game".into()
    } else {
        s
    }
}

/// Initials used by the ASCII fallback art ("Half Life" -> "HL").
pub fn initials(name: &str) -> String {
    let mut out: String = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_' || c == ':')
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(|c| c.to_uppercase())
        .collect();
    if out.is_empty() {
        out.push('?');
    }
    out
}

pub fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{}h {}m", h, m)
    } else if m > 0 {
        format!("{}m", m)
    } else if secs > 0 {
        "<1m".into()
    } else {
        "never".into()
    }
}

/// Unix timestamp -> YYYY-MM-DD (UTC).
/// Local date and time, "2026-12-09 14:03".
pub fn format_local(ts: u64) -> String {
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return format_date(ts);
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}

pub fn format_date(ts: u64) -> String {
    let days = (ts / 86_400) as i64;
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// Split an argument string, honouring single and double quotes.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                has = true;
            }
            None if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            None => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_paths(tag: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("pk-lib-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("config")).unwrap();
        Paths {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
        }
    }

    #[test]
    fn library_versions_backups_and_damage() {
        let p = tmp_paths("ver");
        // Missing: empty, current version.
        let l = Library::load(&p);
        assert!(l.note.is_none() && !l.read_only);
        assert_eq!(l.library.version, LIBRARY_VERSION);

        // A file from before versions: migrated.
        fs::write(p.library_file(), r#"{"games":[{"id":"a","name":"A"}]}"#).unwrap();
        let l = Library::load(&p);
        assert_eq!(l.library.version, 1);
        assert_eq!(l.library.games[0].name, "A");

        // Backups: one per call, newest first, at most LIBRARY_BACKUPS.
        for _ in 0..LIBRARY_BACKUPS + 2 {
            Library::backup(&p).unwrap();
        }
        assert_eq!(backups(&p).len(), LIBRARY_BACKUPS);

        // Damaged: kept aside, the newest backup loaded, with a note.
        fs::write(p.library_file(), "{\"games\": [").unwrap();
        let l = Library::load(&p);
        assert_eq!(l.library.games.len(), 1);
        assert!(l.note.as_deref().unwrap().contains("backup"));
        assert!(!p.library_file().exists());
        let kept = fs::read_dir(&p.config).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("library.json.broken-")
        });
        assert!(kept);

        // From a newer version: shown but read-only.
        fs::write(p.library_file(), r#"{"version":99,"games":[]}"#).unwrap();
        let l = Library::load(&p);
        assert!(l.read_only);
        assert!(l.note.unwrap().contains("newer"));

        // Damaged with no backup: empty, with a note.
        let q = tmp_paths("nobackup");
        fs::write(q.library_file(), "nonsense").unwrap();
        let l = Library::load(&q);
        assert!(l.library.games.is_empty());
        assert!(l.note.unwrap().contains("no backup"));
        let _ = fs::remove_dir_all(p.config.parent().unwrap());
        let _ = fs::remove_dir_all(q.config.parent().unwrap());
    }

    #[test]
    fn categories() {
        let g = |name: &str, cats: &[&str]| Game {
            id: name.into(),
            name: name.into(),
            categories: cats.iter().map(|c| c.to_string()).collect(),
            ..Default::default()
        };
        let mut lib = Library {
            games: vec![g("b", &["RPG", "Favorites"]), g("a", &["rpg"]), g("c", &[])],
            categories: vec!["Favorites".into()],
            ..Default::default()
        };
        lib.sort();
        assert_eq!(
            lib.categories,
            ["Favorites", "rpg"],
            "labels from games are added once, first spelling wins"
        );
        assert_eq!(lib.in_category("RPG").len(), 2, "case-insensitive");
        assert_eq!(
            lib.games.iter().filter(|g| g.categories.is_empty()).count(),
            1
        );
        lib.rename_category("rpg", "Favorites");
        assert_eq!(
            lib.categories,
            ["Favorites"],
            "renaming onto a label merges"
        );
        assert_eq!(lib.get("b").unwrap().categories, ["Favorites"]);
        assert_eq!(lib.add_category(" favorites "), Some("Favorites".into()));
        lib.add_category("Racing");
        lib.move_category("Racing", -1);
        assert_eq!(lib.categories, ["Racing", "Favorites"]);
        lib.delete_category("favorites");
        assert_eq!(lib.games.len(), 3);
        assert!(lib.games.iter().all(|g| g.categories.is_empty()));
        // old library files without the field still load
        let old: Library = serde_json::from_str(r#"{"games":[{"id":"x","name":"X"}]}"#).unwrap();
        assert!(old.categories.is_empty() && old.games[0].categories.is_empty());
    }

    #[test]
    fn slug_works() {
        assert_eq!(slug("Half-Life 2: Episode One"), "half-life-2-episode-one");
        assert_eq!(slug("!!!"), "game");
    }

    #[test]
    fn initials_work() {
        assert_eq!(initials("half life"), "HL");
        assert_eq!(initials("Doom"), "D");
    }

    #[test]
    fn args_split() {
        assert_eq!(
            split_args(r#"-a "b c" 'd e' f"#),
            vec!["-a", "b c", "d e", "f"]
        );
    }

    #[test]
    fn dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_700_000_000), "2023-11-14");
    }
}
