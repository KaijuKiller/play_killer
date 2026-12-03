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
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Library {
    pub games: Vec<Game>,
}

impl Library {
    pub fn load(paths: &Paths) -> Library {
        let mut lib: Library = fs::read_to_string(paths.library_file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        lib.sort();
        lib
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let tmp = paths.library_file().with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(tmp, paths.library_file())?;
        Ok(())
    }

    pub fn sort(&mut self) {
        self.games.sort_by_key(|g| g.name.to_lowercase());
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
