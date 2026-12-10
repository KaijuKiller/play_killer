//! Shortcuts that start a game without opening play_killer: a desktop entry in the
//! applications menu, and a non-Steam game in Steam's library (Steam's `shortcuts.vdf`).
//! Both run `play_killer run <game id>`.

use crate::library::{self, Game};
use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// The program a shortcut starts: this play_killer (the AppImage file itself when running
/// from one, since the path inside it changes every time).
pub fn self_exe() -> Result<PathBuf> {
    if let Some(a) = std::env::var_os("APPIMAGE").filter(|a| !a.is_empty()) {
        return Ok(PathBuf::from(a));
    }
    std::env::current_exe().context("finding play_killer's own program")
}

// ------------------------------------------------------------------ desktop entry

fn applications_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::runners::home().join(".local/share"))
        .join("applications")
}

/// Where a game's desktop entry goes.
pub fn desktop_file(g: &Game) -> PathBuf {
    applications_dir().join(format!("play_killer-{}.desktop", g.id))
}

/// Quotes an argument for a desktop entry's Exec line.
fn exec_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./+,:@".contains(c))
    {
        return s.to_string();
    }
    let mut q = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    // `%` is a field code in Exec lines.
    q.replace('%', "%%")
}

/// The text of a game's desktop entry.
pub fn desktop_entry(g: &Game, exe: &Path) -> String {
    let name: String = g.name.chars().filter(|c| !c.is_control()).collect();
    let icon = g
        .icon
        .as_ref()
        .or(g.cover.as_ref())
        .filter(|p| p.is_file())
        .map(|p| format!("Icon={}\n", p.display()))
        .unwrap_or_else(|| "Icon=applications-games\n".into());
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Play with play_killer\nExec={} run {}\n{}Terminal=false\nCategories=Game;\nX-Play-Killer-Game={}\n",
        name,
        exec_quote(&exe.display().to_string()),
        g.id,
        icon,
        g.id
    )
}

/// Writes (or replaces) a game's desktop entry.
pub fn add_desktop(g: &Game) -> Result<PathBuf> {
    let path = desktop_file(g);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, desktop_entry(g, &self_exe()?))
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

pub fn remove_desktop(g: &Game) {
    let _ = fs::remove_file(desktop_file(g));
}

// ------------------------------------------------------------------ Steam

/// A value in Steam's binary VDF format.
#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Map(Vec<(String, Vdf)>),
    Str(String),
    Int(u32),
}

impl Vdf {
    fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(m) => m
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }
    fn str(&self) -> Option<&str> {
        match self {
            Vdf::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn read_cstr(b: &[u8], i: &mut usize) -> Result<String> {
    let end = b[*i..]
        .iter()
        .position(|&c| c == 0)
        .ok_or_else(|| anyhow!("unterminated text"))?;
    let s = String::from_utf8_lossy(&b[*i..*i + end]).into_owned();
    *i += end + 1;
    Ok(s)
}

fn read_map(b: &[u8], i: &mut usize) -> Result<Vec<(String, Vdf)>> {
    let mut m = Vec::new();
    loop {
        let t = *b.get(*i).ok_or_else(|| anyhow!("file ends early"))?;
        *i += 1;
        if t == 0x08 {
            return Ok(m);
        }
        let key = read_cstr(b, i)?;
        let v = match t {
            0x00 => Vdf::Map(read_map(b, i)?),
            0x01 => Vdf::Str(read_cstr(b, i)?),
            0x02 => {
                let n = b
                    .get(*i..*i + 4)
                    .ok_or_else(|| anyhow!("file ends early"))?;
                *i += 4;
                Vdf::Int(u32::from_le_bytes([n[0], n[1], n[2], n[3]]))
            }
            t => bail!("unknown value type {t:#x}"),
        };
        m.push((key, v));
    }
}

/// Parses a binary VDF file (the root map's entries).
pub fn parse_vdf(b: &[u8]) -> Result<Vec<(String, Vdf)>> {
    let mut i = 0;
    let m = read_map(b, &mut i)?;
    // The file ends with the root's own end byte.
    Ok(m)
}

fn write_map(m: &[(String, Vdf)], out: &mut Vec<u8>) {
    for (k, v) in m {
        let t = match v {
            Vdf::Map(_) => 0x00,
            Vdf::Str(_) => 0x01,
            Vdf::Int(_) => 0x02,
        };
        out.push(t);
        out.extend(k.as_bytes());
        out.push(0);
        match v {
            Vdf::Map(m) => write_map(m, out),
            Vdf::Str(s) => {
                out.extend(s.as_bytes());
                out.push(0);
            }
            Vdf::Int(n) => out.extend(n.to_le_bytes()),
        }
    }
    out.push(0x08);
}

pub fn write_vdf(m: &[(String, Vdf)]) -> Vec<u8> {
    let mut out = Vec::new();
    write_map(m, &mut out);
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The id Steam gives a non-Steam game (also the name of its artwork files).
pub fn steam_app_id(exe: &str, name: &str) -> u32 {
    crc32(format!("{exe}{name}").as_bytes()) | 0x8000_0000
}

/// Steam's per-account config folders (`userdata/<account>/config`) of a native Steam.
pub fn steam_accounts() -> Vec<PathBuf> {
    let h = crate::runners::home();
    let mut roots: Vec<PathBuf> = [
        ".steam/steam",
        ".local/share/Steam",
        ".steam/debian-installation",
    ]
    .iter()
    .map(|r| h.join(r))
    .filter_map(|p| p.canonicalize().ok())
    .collect();
    roots.dedup();
    let mut v = Vec::new();
    for r in roots {
        let Ok(rd) = fs::read_dir(r.join("userdata")) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name != "0" && name.chars().all(|c| c.is_ascii_digit()) && e.path().is_dir() {
                v.push(e.path().join("config"));
            }
        }
    }
    v.sort();
    v.dedup();
    v
}

/// Whether the Steam client is running (it rewrites shortcuts.vdf when it exits).
pub fn steam_running() -> bool {
    let Ok(rd) = fs::read_dir("/proc") else {
        return false;
    };
    rd.flatten().any(|e| {
        fs::read_to_string(e.path().join("comm"))
            .map(|c| c.trim() == "steam")
            .unwrap_or(false)
    })
}

/// Adds (or updates) `g` in one account's shortcuts.vdf, and puts its cover in as the
/// library artwork. Returns the shortcut's app id.
pub fn add_steam_to(config: &Path, g: &Game, exe: &Path) -> Result<u32> {
    let file = config.join("shortcuts.vdf");
    let mut root = match fs::read(&file) {
        Ok(b) if !b.is_empty() => {
            parse_vdf(&b).with_context(|| format!("reading {}", file.display()))?
        }
        _ => vec![("shortcuts".to_string(), Vdf::Map(vec![]))],
    };
    if !root
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("shortcuts"))
    {
        root.push(("shortcuts".into(), Vdf::Map(vec![])));
    }
    let list = root
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("shortcuts"))
        .map(|(_, v)| v)
        .unwrap();
    let Vdf::Map(entries) = list else {
        bail!("{} has an unexpected layout", file.display());
    };
    let quoted = format!("\"{}\"", exe.display());
    let options = format!("run {}", g.id);
    let appid = steam_app_id(&quoted, &g.name);
    let dir = exe
        .parent()
        .map(|d| format!("\"{}\"", d.display()))
        .unwrap_or_default();
    let icon = g
        .icon
        .as_ref()
        .filter(|p| p.is_file())
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let entry = vec![
        ("appid".to_string(), Vdf::Int(appid)),
        ("AppName".into(), Vdf::Str(g.name.clone())),
        ("Exe".into(), Vdf::Str(quoted)),
        ("StartDir".into(), Vdf::Str(dir)),
        ("icon".into(), Vdf::Str(icon)),
        ("ShortcutPath".into(), Vdf::Str(String::new())),
        ("LaunchOptions".into(), Vdf::Str(options.clone())),
        ("IsHidden".into(), Vdf::Int(0)),
        ("AllowDesktopConfig".into(), Vdf::Int(1)),
        ("AllowOverlay".into(), Vdf::Int(1)),
        ("OpenVR".into(), Vdf::Int(0)),
        ("Devkit".into(), Vdf::Int(0)),
        ("DevkitGameID".into(), Vdf::Str(String::new())),
        ("DevkitOverrideAppID".into(), Vdf::Int(0)),
        ("LastPlayTime".into(), Vdf::Int(0)),
        ("FlatpakAppID".into(), Vdf::Str(String::new())),
        (
            "tags".into(),
            Vdf::Map(vec![("0".into(), Vdf::Str("play_killer".into()))]),
        ),
    ];
    // The same game added before (its launch options name it) is replaced in place.
    let existing = entries
        .iter()
        .position(|(_, v)| v.get("LaunchOptions").and_then(Vdf::str) == Some(options.as_str()));
    match existing {
        Some(i) => entries[i].1 = Vdf::Map(entry),
        None => {
            let n = entries.len();
            entries.push((n.to_string(), Vdf::Map(entry)));
        }
    }
    fs::create_dir_all(config)?;
    if file.exists() {
        let _ = fs::copy(&file, config.join("shortcuts.vdf.play_killer-backup"));
    }
    let tmp = config.join("shortcuts.vdf.part");
    fs::write(&tmp, write_vdf(&root))?;
    fs::rename(&tmp, &file).with_context(|| format!("writing {}", file.display()))?;
    if let Some(cover) = g.cover.as_ref().filter(|p| p.is_file()) {
        let ext = cover
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "png".into());
        let grid = config.join("grid");
        let _ = fs::create_dir_all(&grid);
        let _ = fs::copy(cover, grid.join(format!("{appid}p.{ext}")));
    }
    Ok(appid)
}

/// Adds `g` to Steam for every Steam account on this computer. Steam must be closed.
pub fn add_steam(g: &Game) -> Result<usize> {
    let accounts = steam_accounts();
    if accounts.is_empty() {
        bail!("No Steam account found (looked in ~/.steam/steam and ~/.local/share/Steam). Start Steam and sign in once first. Steam's Flatpak isn't supported: it can't start programs outside its sandbox.");
    }
    if steam_running() {
        bail!("Steam is running. Close it first (Steam › Exit): it rewrites its list of non-Steam games when it exits.");
    }
    let exe = self_exe()?;
    for a in &accounts {
        add_steam_to(a, g, &exe)?;
    }
    Ok(accounts.len())
}

/// Finds a game by id, by exact name (any case), or by a part of its name that only one
/// game has.
pub fn find<'a>(games: &'a [Game], query: &str) -> Result<&'a Game, String> {
    let q = query.trim();
    if let Some(g) = games.iter().find(|g| g.id == q) {
        return Ok(g);
    }
    if let Some(g) = games.iter().find(|g| g.name.eq_ignore_ascii_case(q)) {
        return Ok(g);
    }
    let ql = q.to_lowercase();
    let slug = library::slug(q);
    let m: Vec<&Game> = games
        .iter()
        .filter(|g| {
            g.name.to_lowercase().contains(&ql)
                || (!slug.is_empty() && library::slug(&g.name).contains(&slug))
        })
        .collect();
    match m.len() {
        1 => Ok(m[0]),
        0 => Err(format!("No game matches \"{q}\" (play_killer --list shows them all)")),
        _ => Err(format!(
            "\"{q}\" matches {} games: {}. Use more of the name, or the id from play_killer --list.",
            m.len(),
            m.iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_app_ids() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert!(steam_app_id("\"/x\"", "Game") & 0x8000_0000 != 0);
    }

    #[test]
    fn steam_shortcuts_round_trip() {
        let d = std::env::temp_dir().join(format!("pk-steam-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let cfg = d.join("userdata/123/config");
        fs::create_dir_all(&cfg).unwrap();
        // An existing shortcut with fields play_killer doesn't know survives.
        let other = vec![(
            "shortcuts".to_string(),
            Vdf::Map(vec![(
                "0".into(),
                Vdf::Map(vec![
                    ("appid".into(), Vdf::Int(0x8000_0001)),
                    ("AppName".into(), Vdf::Str("Other".into())),
                    ("SomethingNew".into(), Vdf::Int(7)),
                ]),
            )]),
        )];
        fs::write(cfg.join("shortcuts.vdf"), write_vdf(&other)).unwrap();
        let cover = d.join("c.jpg");
        fs::write(&cover, "img").unwrap();
        let g = Game {
            id: "abc".into(),
            name: "Some Game".into(),
            cover: Some(cover),
            ..Default::default()
        };
        let exe = Path::new("/opt/play killer/play_killer");
        let id = add_steam_to(&cfg, &g, exe).unwrap();
        let id2 = add_steam_to(&cfg, &g, exe).unwrap();
        assert_eq!(id, id2);
        let root = parse_vdf(&fs::read(cfg.join("shortcuts.vdf")).unwrap()).unwrap();
        let Vdf::Map(list) = &root[0].1 else { panic!() };
        assert_eq!(list.len(), 2, "added once, then updated in place");
        assert_eq!(list[0].1.get("SomethingNew"), Some(&Vdf::Int(7)));
        let e = &list[1].1;
        assert_eq!(list[1].0, "1");
        assert_eq!(
            e.get("Exe").and_then(Vdf::str),
            Some("\"/opt/play killer/play_killer\"")
        );
        assert_eq!(e.get("LaunchOptions").and_then(Vdf::str), Some("run abc"));
        assert_eq!(e.get("appid"), Some(&Vdf::Int(id)));
        assert!(cfg.join(format!("grid/{id}p.jpg")).is_file());
        assert!(cfg.join("shortcuts.vdf.play_killer-backup").is_file());
        // A new file is created when there was none.
        let cfg2 = d.join("userdata/456/config");
        add_steam_to(&cfg2, &g, exe).unwrap();
        assert!(parse_vdf(&fs::read(cfg2.join("shortcuts.vdf")).unwrap()).is_ok());
        assert!(parse_vdf(&[0x00, b'a']).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn desktop_entries_and_lookup() {
        let g = Game {
            id: "x1".into(),
            name: "50% Off: \"Deluxe\"".into(),
            ..Default::default()
        };
        let e = desktop_entry(&g, Path::new("/home/a b/play_killer"));
        assert!(e.contains("Exec=\"/home/a b/play_killer\" run x1\n"), "{e}");
        assert!(e.contains("Name=50% Off: \"Deluxe\"\n"));
        assert!(e.contains("Icon=applications-games"));
        assert_eq!(exec_quote("/usr/bin/pk"), "/usr/bin/pk");
        assert_eq!(exec_quote("/a/100%"), "\"/a/100%%\"");

        let games = vec![
            Game {
                id: "1".into(),
                name: "Spyro the Dragon".into(),
                ..Default::default()
            },
            Game {
                id: "2".into(),
                name: "Spyro 2".into(),
                ..Default::default()
            },
            Game {
                id: "3".into(),
                name: "Half-Life".into(),
                ..Default::default()
            },
        ];
        assert_eq!(find(&games, "2").unwrap().id, "2");
        assert_eq!(find(&games, "spyro 2").unwrap().id, "2");
        assert_eq!(find(&games, "half life").unwrap().id, "3");
        assert_eq!(find(&games, "dragon").unwrap().id, "1");
        assert!(find(&games, "spyro").unwrap_err().contains("2 games"));
        assert!(find(&games, "zelda").is_err());
    }
}
