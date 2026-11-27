//! Minimal SteamGridDB client (https://www.steamgriddb.com/api/v2) for custom covers & icons.

use crate::downloads::{agent, http_error, USER_AGENT};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;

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

fn get(key: &str, url: &str) -> Result<Value> {
    let resp = agent()
        .get(url)
        .set("User-Agent", USER_AGENT)
        .set("Authorization", &format!("Bearer {}", key.trim()))
        .call();
    let v: Value = match resp {
        Ok(r) => r.into_json()?,
        Err(ureq::Error::Status(401, _)) | Err(ureq::Error::Status(403, _)) => {
            bail!("SteamGridDB rejected the API key")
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
        &format!("{}/search/autocomplete/{}", BASE, encode(term)),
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
            BASE, game_id
        ),
        ImageKind::Icon => format!("{}/icons/game/{}?types=static", BASE, game_id),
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
}
