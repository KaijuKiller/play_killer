//! The opt-in update check: one request to GitHub for play_killer's newest release, at most
//! once a day, only when switched on in Options. It only tells; it never downloads.

use crate::downloads::{agent, http_error, USER_AGENT};
use anyhow::{anyhow, Result};

/// How long between checks.
pub const INTERVAL_SECS: u64 = 24 * 60 * 60;

/// A release newer than this play_killer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// `owner/repo` from the package's repository URL.
pub fn repo() -> Option<&'static str> {
    let r = env!("CARGO_PKG_REPOSITORY").trim_end_matches('/');
    let r = r.strip_prefix("https://github.com/")?;
    (r.split('/').count() == 2).then_some(r)
}

/// `v1.2.3`, `1.2.3-rc1` → (1, 2, 3). None for anything else.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let v = (it.next()??, it.next()??, it.next().unwrap_or(Some(0))?);
    it.next().is_none().then_some(v)
}

/// The newest release in a GitHub releases list (drafts skipped, pre-releases counted, since
/// play_killer publishes those), if it's newer than `current`.
pub fn newer(releases: &serde_json::Value, current: &str) -> Option<Release> {
    let cur = parse_version(current)?;
    releases
        .as_array()?
        .iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            Some((
                parse_version(tag)?,
                tag.trim_start_matches('v').to_string(),
                r["html_url"].as_str().unwrap_or("").to_string(),
            ))
        })
        .filter(|(v, _, _)| *v > cur)
        .max_by_key(|(v, _, _)| *v)
        .map(|(_, version, url)| Release { version, url })
}

/// Asks GitHub. Ok(None): this is the newest.
pub fn check() -> Result<Option<Release>> {
    let repo = repo().ok_or_else(|| anyhow!("no GitHub repository is set for this build"))?;
    let v: serde_json::Value = agent()
        .get(&format!(
            "https://api.github.com/repos/{repo}/releases?per_page=10"
        ))
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(http_error)?
        .into_json()?;
    Ok(newer(&v, env!("CARGO_PKG_VERSION")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_releases() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10.0-rc1"), Some((0, 10, 0)));
        assert_eq!(parse_version("1.0"), Some((1, 0, 0)));
        assert_eq!(parse_version("nightly"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        let list = serde_json::json!([
            {"tag_name": "v1.2.0", "draft": true, "html_url": "d"},
            {"tag_name": "v1.1.0", "prerelease": true, "html_url": "https://x/v1.1.0"},
            {"tag_name": "v0.9.0", "html_url": "o"},
            {"tag_name": "weird"}
        ]);
        assert_eq!(
            newer(&list, "1.0.0"),
            Some(Release {
                version: "1.1.0".into(),
                url: "https://x/v1.1.0".into()
            })
        );
        assert_eq!(newer(&list, "1.1.0"), None);
        assert!(repo().is_some());
    }
}
