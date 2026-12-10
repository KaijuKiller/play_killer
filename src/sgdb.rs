//! Minimal SteamGridDB client (https://www.steamgriddb.com/api/v2) for custom covers & icons.

use crate::downloads::{agent, http_error, USER_AGENT};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The error when SteamGridDB refuses the key (no point asking again with it).
pub const KEY_REJECTED: &str = "SteamGridDB rejected the API key";

const BASE: &str = "https://www.steamgriddb.com/api/v2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Cover,
    Icon,
}

impl ImageKind {
    pub fn label(self) -> &'static str {
        match self {
            ImageKind::Cover => "Covers",
            ImageKind::Icon => "Icons",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SgdbGame {
    pub id: u64,
    pub name: String,
    pub year: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SgdbImage {
    pub id: u64,
    pub url: String,
    pub thumb: String,
    pub width: u64,
    pub height: u64,
    pub style: String,
    pub author: String,
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// The API address (tests point it at a local server).
fn base() -> String {
    #[cfg(test)]
    if let Ok(u) = std::env::var("PK_SGDB_TEST_URL") {
        return u;
    }
    BASE.to_string()
}

fn get(key: &str, url: &str) -> Result<Value> {
    let resp = agent()
        .get(url)
        .set("User-Agent", USER_AGENT)
        .set("Authorization", &format!("Bearer {}", key.trim()))
        .call();
    let v: Value = match resp {
        Ok(r) => r.into_json()?,
        Err(ureq::Error::Status(401, _)) | Err(ureq::Error::Status(403, _)) => {
            bail!(KEY_REJECTED)
        }
        Err(ureq::Error::Status(404, _)) => return Ok(Value::Array(vec![])),
        Err(e) => return Err(http_error(e)),
    };
    if v["success"].as_bool() == Some(false) {
        bail!("SteamGridDB error: {}", v["errors"]);
    }
    Ok(v["data"].clone())
}

pub fn search(key: &str, term: &str) -> Result<Vec<SgdbGame>> {
    let data = get(
        key,
        &format!("{}/search/autocomplete/{}", base(), encode(term)),
    )?;
    Ok(data
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| SgdbGame {
            id: g["id"].as_u64().unwrap_or(0),
            name: g["name"].as_str().unwrap_or("?").to_string(),
            year: g["release_date"]
                .as_u64()
                .map(|t| crate::library::format_date(t)[..4].to_string()),
        })
        .collect())
}

pub fn images(key: &str, game_id: u64, kind: ImageKind) -> Result<Vec<SgdbImage>> {
    let url = match kind {
        ImageKind::Cover => format!(
            "{}/grids/game/{}?dimensions=600x900,342x482,660x930&types=static",
            base(),
            game_id
        ),
        ImageKind::Icon => format!("{}/icons/game/{}?types=static", base(), game_id),
    };
    let data = get(key, &url)?;
    let arr = data
        .as_array()
        .ok_or_else(|| anyhow!("unexpected response"))?;
    Ok(arr
        .iter()
        .map(|i| SgdbImage {
            id: i["id"].as_u64().unwrap_or(0),
            url: i["url"].as_str().unwrap_or("").to_string(),
            thumb: i["thumb"].as_str().unwrap_or("").to_string(),
            width: i["width"].as_u64().unwrap_or(0),
            height: i["height"].as_u64().unwrap_or(0),
            style: i["style"].as_str().unwrap_or("").to_string(),
            author: i["author"]["name"]
                .as_str()
                .unwrap_or("unknown")
                .to_string(),
        })
        .filter(|i| !i.url.is_empty())
        .collect())
}

/// Letters and digits of a title, lower case, for comparing names that differ only in
/// punctuation ("Zelda - Twilight Princess" and "Zelda: Twilight Princess").
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The search result that is surely the game called `term`: one with the same name, else the
/// first result if one name begins with the other. None rather than a wrong guess.
pub fn best_match<'a>(term: &str, games: &'a [SgdbGame]) -> Option<&'a SgdbGame> {
    let t = norm(term);
    if t.is_empty() {
        return None;
    }
    games.iter().find(|g| norm(&g.name) == t).or_else(|| {
        games.first().filter(|g| {
            let n = norm(&g.name);
            !n.is_empty() && (n.starts_with(&t) || t.starts_with(&n))
        })
    })
}

/// Finds the game called `name` and downloads its top-rated cover (600×900 preferred) into
/// `dir` as `<game id>-<image id>.<ext>`. Ok(None) when there's no sure match or no cover.
pub fn auto_cover(key: &str, name: &str, dir: &Path, game_id: &str) -> Result<Option<PathBuf>> {
    let games = search(key, name)?;
    let Some(g) = best_match(name, &games) else {
        return Ok(None);
    };
    let imgs = images(key, g.id, ImageKind::Cover)?;
    let Some(img) = imgs
        .iter()
        .find(|i| i.width == 600 && i.height == 900)
        .or_else(|| imgs.first())
    else {
        return Ok(None);
    };
    let dest = dir.join(format!("{}-{}.{}", game_id, img.id, ext_of(&img.url)));
    crate::downloads::download_to(&img.url, &dest, &[], |_, _| {})?;
    Ok(Some(dest))
}

/// File extension of an image URL (defaults to png).
pub fn ext_of(url: &str) -> String {
    let last = url.rsplit('/').next().unwrap_or("");
    let last = last.split('?').next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((_, e)) if e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()) => {
            e.to_lowercase()
        }
        _ => "png".into(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes() {
        assert_eq!(super::encode("Half Life 2"), "Half%20Life%202");
        assert_eq!(super::ext_of("https://x/y/abc.webp?x=1"), "webp");
        assert_eq!(super::ext_of("https://x/y/abc"), "png");
    }

    #[test]
    fn matches_only_sure_names() {
        let g = |id, name: &str| super::SgdbGame {
            id,
            name: name.into(),
            year: None,
        };
        let r = [
            g(1, "Spyro 2: Ripto's Rage!"),
            g(2, "Spyro the Dragon"),
            g(3, "The Legend of Zelda: Twilight Princess"),
        ];
        let id = |t: &str| super::best_match(t, &r).map(|g| g.id);
        assert_eq!(id("Spyro the Dragon"), Some(2));
        assert_eq!(id("The Legend of Zelda - Twilight Princess"), Some(3));
        assert_eq!(id("Spyro 2"), Some(1));
        assert_eq!(id("Crash Bandicoot"), None);
        assert_eq!(id("---"), None);
        assert_eq!(super::best_match("x", &[]).map(|g| g.id), None);
    }
}
