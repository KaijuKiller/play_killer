//! Finding an emulator's games in a folder: one entry per game, with a readable name.
//!
//! Track files listed by a `.cue`, `.gdi` or `.m3u` aren't games of their own, and the discs
//! of a multi-disc game become one entry that starts disc 1.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// How deep to look into sub-folders (one folder per game is common).
const DEPTH: usize = 3;

/// A game found in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomGame {
    pub name: String,
    pub path: PathBuf,
    /// How many discs were found for it (1 for most games).
    pub discs: usize,
}

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// The `(…)` and `[…]` groups in a file name, with what's outside them.
fn groups(stem: &str) -> (String, Vec<String>) {
    let (mut outside, mut tags, mut cur) = (String::new(), Vec::new(), String::new());
    let mut depth = 0;
    for c in stem.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                if depth == 1 {
                    cur.clear();
                    continue;
                }
            }
            ')' | ']' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    tags.push(cur.trim().to_string());
                    continue;
                }
            }
            _ => {}
        }
        if depth > 0 {
            cur.push(c);
        } else {
            outside.push(c);
        }
    }
    (outside, tags)
}

/// "Disc 2", "Disk 2 of 3", "CD2" → 2.
fn disc_tag(tag: &str) -> Option<u32> {
    let t = tag.to_lowercase();
    let rest = ["disc", "disk", "cd"]
        .iter()
        .find_map(|w| t.strip_prefix(w))?
        .trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub fn disc_number(stem: &str) -> Option<u32> {
    groups(stem).1.iter().find_map(|t| disc_tag(t))
}

/// "Legend of Zelda, The - Twilight Princess (USA) [!]" → "The Legend of Zelda - Twilight Princess".
pub fn clean_name(stem: &str) -> String {
    let (outside, _) = groups(stem);
    let s = outside.replace('_', " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(|c: char| c == '-' || c == '.' || c.is_whitespace());
    for article in ["The", "A", "An"] {
        let tail = format!(", {}", article);
        if let Some(i) = s.find(&tail) {
            let after = &s[i + tail.len()..];
            if after.is_empty() || after.starts_with(" -") || after.starts_with(':') {
                return format!("{} {}{}", article, &s[..i], after);
            }
        }
    }
    if s.is_empty() {
        stem.to_string()
    } else {
        s.to_string()
    }
}

/// The name without its disc tag, keeping region and version tags, to tell discs of one game
/// apart from different releases.
fn release_key(stem: &str) -> String {
    let (outside, tags) = groups(stem);
    let tags: Vec<String> = tags
        .into_iter()
        .filter(|t| disc_tag(t).is_none())
        .map(|t| t.to_lowercase())
        .collect();
    format!("{}|{}", clean_name(&outside).to_lowercase(), tags.join("|"))
}

/// Files a `.cue`, `.gdi` or `.m3u` lists, lower-cased (file names on discs often differ in case).
fn listed_files(p: &Path) -> Vec<String> {
    let Ok(text) = fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()) else {
        return vec![];
    };
    let dir = p.parent().unwrap_or(Path::new(""));
    let names: Vec<String> = match ext_of(p).as_str() {
        "m3u" => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect(),
        "cue" => text
            .lines()
            .filter_map(|l| {
                let l = l.trim();
                let rest = l
                    .strip_prefix("FILE ")
                    .or_else(|| l.strip_prefix("file "))?;
                Some(match rest.strip_prefix('"') {
                    Some(q) => q.split('"').next()?.to_string(),
                    None => rest.split_whitespace().next()?.to_string(),
                })
            })
            .collect(),
        "gdi" => text
            .lines()
            .skip(1)
            .filter_map(|l| {
                // number, start sector, type, sector size, file name (maybe quoted), offset
                let l = l.trim();
                let mut it = l.splitn(5, char::is_whitespace).skip(4);
                let rest = it.next()?.trim_start();
                Some(match rest.strip_prefix('"') {
                    Some(q) => q.split('"').next()?.to_string(),
                    None => rest.split_whitespace().next()?.to_string(),
                })
            })
            .collect(),
        _ => vec![],
    };
    names
        .into_iter()
        .map(|n| {
            let n = n.replace('\\', "/");
            let p = Path::new(&n);
            let full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                dir.join(p)
            };
            full.to_string_lossy().to_lowercase()
        })
        .collect()
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// The games in `dir` with one of `exts`, leaving out `skip` (already in the library),
/// sorted by name.
pub fn scan(dir: &Path, exts: &[&str], skip: &[PathBuf]) -> Vec<RomGame> {
    let mut files = Vec::new();
    walk(dir, DEPTH, &mut files);
    files.retain(|p| exts.contains(&ext_of(p).as_str()));
    let listed: HashSet<String> = files
        .iter()
        .filter(|p| matches!(ext_of(p).as_str(), "m3u" | "cue" | "gdi"))
        .flat_map(|p| listed_files(p))
        .collect();
    files.retain(|p| !listed.contains(&p.to_string_lossy().to_lowercase()));

    // Discs of one release become one game (the lowest disc).
    let mut by_release: HashMap<String, Vec<(u32, PathBuf)>> = HashMap::new();
    let mut order = Vec::new();
    for p in files {
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let key = format!(
            "{}|{}",
            p.parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            release_key(&stem)
        );
        let disc = disc_number(&stem).unwrap_or(0);
        if !by_release.contains_key(&key) {
            order.push(key.clone());
        }
        by_release.entry(key).or_default().push((disc, p));
    }
    let mut games: Vec<RomGame> = order
        .into_iter()
        .filter_map(|k| {
            let mut v = by_release.remove(&k)?;
            v.sort();
            let discs = v.len();
            let path = v.swap_remove(0).1;
            Some(RomGame {
                name: String::new(),
                path,
                discs,
            })
        })
        .filter(|g| !skip.contains(&g.path))
        .collect();

    // Readable names; releases that would share one keep their tags (region, version…).
    let stem = |g: &RomGame| {
        g.path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut count: HashMap<String, usize> = HashMap::new();
    for g in &games {
        *count
            .entry(clean_name(&stem(g)).to_lowercase())
            .or_default() += 1;
    }
    for g in &mut games {
        let s = stem(g);
        let clean = clean_name(&s);
        g.name = if count[&clean.to_lowercase()] > 1 {
            let (_, tags) = groups(&s);
            let tags: Vec<String> = tags
                .into_iter()
                .filter(|t| disc_tag(t).is_none() && !t.is_empty())
                .map(|t| format!("({})", t))
                .collect();
            if tags.is_empty() {
                format!("{} ({})", clean, ext_of(&g.path))
            } else {
                format!("{} {}", clean, tags.join(" "))
            }
        } else {
            clean
        };
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            clean_name("Final Fantasy VII (USA) (Disc 1)"),
            "Final Fantasy VII"
        );
        assert_eq!(
            clean_name("Legend of Zelda, The - Twilight Princess (USA) [!]"),
            "The Legend of Zelda - Twilight Princess"
        );
        assert_eq!(clean_name("crash_bandicoot"), "crash bandicoot");
        assert_eq!(clean_name("(USA)"), "(USA)");
        assert_eq!(disc_number("Game (USA) (Disc 2 of 3)"), Some(2));
        assert_eq!(disc_number("Game [CD2]"), Some(2));
        assert_eq!(disc_number("Game (USA)"), None);
    }

    #[test]
    fn scans_folders() {
        let d = std::env::temp_dir().join(format!("pk-roms-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let w = |rel: &str, text: &str| {
            let p = d.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        // a cue with its tracks, in its own folder
        w(
            "Spyro/Spyro the Dragon (USA).cue",
            "FILE \"Spyro the Dragon (USA) (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\nFILE \"Spyro the Dragon (USA) (Track 2).bin\" BINARY\n",
        );
        w("Spyro/Spyro the Dragon (USA) (Track 1).bin", "x");
        w("Spyro/SPYRO THE DRAGON (USA) (TRACK 2).BIN", "x");
        // three discs without a playlist
        for n in 1..=3 {
            w(&format!("Final Fantasy VII (USA) (Disc {}).chd", n), "x");
        }
        // a playlist and the discs it lists
        w(
            "Parasite Eve (USA).m3u",
            "Parasite Eve (USA) (Disc 1).chd\nParasite Eve (USA) (Disc 2).chd\n",
        );
        w("Parasite Eve (USA) (Disc 1).chd", "x");
        w("Parasite Eve (USA) (Disc 2).chd", "x");
        // two releases of one game, a file of another kind, a hidden one, one already added
        w("Ridge Racer (USA).chd", "x");
        w("Ridge Racer (Europe).chd", "x");
        w("readme.txt", "x");
        w(".hidden.chd", "x");
        w("Tekken 3 (USA).chd", "x");
        let exts = ["cue", "chd", "m3u", "bin"];
        let got = scan(&d, &exts, &[d.join("Tekken 3 (USA).chd")]);
        let names: Vec<(&str, usize)> = got.iter().map(|g| (g.name.as_str(), g.discs)).collect();
        assert_eq!(
            names,
            vec![
                ("Final Fantasy VII", 3),
                ("Parasite Eve", 1),
                ("Ridge Racer (Europe)", 1),
                ("Ridge Racer (USA)", 1),
                ("Spyro the Dragon", 1),
            ]
        );
        assert!(got[0]
            .path
            .ends_with("Final Fantasy VII (USA) (Disc 1).chd"));
        assert!(got[1].path.ends_with("Parasite Eve (USA).m3u"));
        assert!(got[4].path.ends_with("Spyro the Dragon (USA).cue"));
        let _ = fs::remove_dir_all(&d);
    }
}
