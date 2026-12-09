//! Direct Proton / Wine downloads from GitHub releases, with progress reporting.

use crate::app::AppEvent;
use crate::config::Paths;
use crate::runners::RunnerKind;
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = concat!("play_killer/", env!("CARGO_PKG_VERSION"));

pub struct Source {
    pub name: &'static str,
    pub repo: &'static str,
    pub kind: RunnerKind,
    pub filter: fn(&str) -> bool,
}

fn is_tarball(n: &str) -> bool {
    n.ends_with(".tar.gz") || n.ends_with(".tar.xz")
}
fn is_tar_xz(n: &str) -> bool {
    n.ends_with(".tar.xz")
}
fn is_kron4ek(n: &str) -> bool {
    n.ends_with("-amd64.tar.xz") || n.ends_with("-amd64-wow64.tar.xz")
}

pub static SOURCES: &[Source] = &[
    Source {
        name: "GE-Proton",
        repo: "GloriousEggroll/proton-ge-custom",
        kind: RunnerKind::Proton,
        filter: is_tarball,
    },
    Source {
        name: "Wine-GE",
        repo: "GloriousEggroll/wine-ge-custom",
        kind: RunnerKind::Wine,
        filter: is_tar_xz,
    },
    Source {
        name: "Kron4ek Wine",
        repo: "Kron4ek/Wine-Builds",
        kind: RunnerKind::Wine,
        filter: is_kron4ek,
    },
];

#[derive(Debug, Clone)]
pub struct Asset {
    pub tag: String,
    pub name: String,
    pub url: String,
    pub size: u64,
    pub published: String,
}

impl Asset {
    /// CPU the download is built for. Releases without an arch in the name are x86-64 builds.
    pub fn arch(&self) -> crate::runners::Arch {
        crate::runners::Arch::from_name(&self.name).unwrap_or(crate::runners::Arch::X86_64)
    }
}

pub fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .build()
}

pub fn http_error(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, resp) => anyhow!("HTTP {} from {}", code, resp.get_url()),
        ureq::Error::Transport(t) => anyhow!("network error: {}", t),
    }
}

/// List downloadable archives for a source, newest release first.
pub fn fetch_assets(source: &Source) -> Result<Vec<Asset>> {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=40",
        source.repo
    );
    let v: serde_json::Value = agent()
        .get(&url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(http_error)?
        .into_json()?;
    let mut out = Vec::new();
    for rel in v
        .as_array()
        .ok_or_else(|| anyhow!("unexpected GitHub response"))?
    {
        let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
        let published = rel["published_at"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(10)
            .collect::<String>();
        for a in rel["assets"].as_array().into_iter().flatten() {
            let name = a["name"].as_str().unwrap_or("");
            if !(source.filter)(name) {
                continue;
            }
            out.push(Asset {
                tag: tag.clone(),
                name: name.to_string(),
                url: a["browser_download_url"].as_str().unwrap_or("").to_string(),
                size: a["size"].as_u64().unwrap_or(0),
                published: published.clone(),
            });
        }
    }
    Ok(out)
}

/// Stream `url` into `dest`, calling `progress(done, total)` as data arrives.
pub fn download_to(
    url: &str,
    dest: &Path,
    headers: &[(&str, &str)],
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let mut req = agent().get(url).set("User-Agent", USER_AGENT);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req.call().map_err(http_error)?;
    let total: u64 = resp
        .header("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let part = dest.with_extension("part");
    let mut reader = resp.into_reader();
    let mut file = File::create(&part)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    progress(0, total);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    file.flush()?;
    drop(file);
    if total > 0 && done < total {
        let _ = fs::remove_file(&part);
        bail!("download interrupted ({} of {} bytes)", done, total);
    }
    fs::rename(&part, dest)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Downloading,
    Extracting,
    Done,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Job {
    pub asset: String,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub stage: Stage,
    pub ended: Option<Instant>,
}

impl Job {
    pub fn ratio(&self) -> f64 {
        match self.stage {
            Stage::Done => 1.0,
            _ if self.total == 0 => 0.0,
            _ => (self.done as f64 / self.total as f64).clamp(0.0, 1.0),
        }
    }
    pub fn active(&self) -> bool {
        matches!(self.stage, Stage::Downloading | Stage::Extracting)
    }
}

pub type JobHandle = Arc<Mutex<Job>>;

pub fn start(asset: Asset, kind: RunnerKind, paths: Paths, tx: Sender<AppEvent>) -> JobHandle {
    let job = Arc::new(Mutex::new(Job {
        asset: asset.name.clone(),
        label: asset.tag.clone(),
        done: 0,
        total: asset.size,
        stage: Stage::Downloading,
        ended: None,
    }));
    let j = job.clone();
    thread::spawn(move || {
        let res = run_job(&asset, kind, &paths, &j);
        if let Ok(mut g) = j.lock() {
            g.stage = match &res {
                Ok(_) => Stage::Done,
                Err(e) => Stage::Failed(e.to_string()),
            };
            g.ended = Some(Instant::now());
        }
        let _ = tx.send(AppEvent::RunnerInstalled(
            asset.tag.clone(),
            res.map_err(|e| e.to_string()),
        ));
    });
    job
}

struct Counting<R> {
    inner: R,
    progress: Box<dyn FnMut(u64)>,
    n: u64,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n += k as u64;
        (self.progress)(self.n);
        Ok(k)
    }
}

fn run_job(asset: &Asset, kind: RunnerKind, paths: &Paths, job: &JobHandle) -> Result<()> {
    let tmp = paths.downloads().join(&asset.name);
    download_to(&asset.url, &tmp, &[], |d, t| {
        if let Ok(mut g) = job.lock() {
            g.done = d;
            if t > 0 {
                g.total = t;
            }
        }
    })?;

    let size = fs::metadata(&tmp)?.len();
    if let Ok(mut g) = job.lock() {
        g.stage = Stage::Extracting;
        g.done = 0;
        g.total = size;
    }
    let dest = match kind {
        RunnerKind::Proton => paths.runners_proton(),
        RunnerKind::Wine | RunnerKind::Native => paths.runners_wine(),
    };
    let j = job.clone();
    let top = extract_archive(&tmp, &asset.name, &dest, move |n| {
        if let Ok(mut g) = j.lock() {
            g.done = n;
        }
    })?;
    let mut reg = load_installed(paths);
    reg.insert(asset.name.clone(), dest.join(top));
    save_installed(paths, &reg)?;
    let _ = fs::remove_file(&tmp);
    Ok(())
}

/// Extract a .tar.gz / .tar.xz runner archive into `dest`; returns its top-level folder name.
pub fn extract_archive(
    archive: &Path,
    name: &str,
    dest: &Path,
    progress: impl FnMut(u64) + 'static,
) -> Result<String> {
    let counting = Counting {
        inner: File::open(archive)?,
        progress: Box::new(progress),
        n: 0,
    };
    let reader: Box<dyn Read> = if name.ends_with(".gz") {
        Box::new(flate2::read::GzDecoder::new(counting))
    } else if name.ends_with(".xz") {
        Box::new(xz2::read::XzDecoder::new(counting))
    } else {
        bail!("unsupported archive format: {}", name);
    };
    let mut ar = tar::Archive::new(reader);
    ar.set_preserve_permissions(true);
    let mut top: Option<String> = None;
    for entry in ar.entries()? {
        let mut entry = entry?;
        if top.is_none() {
            if let Some(c) = entry.path()?.components().next() {
                top = Some(c.as_os_str().to_string_lossy().into_owned());
            }
        }
        // unpack_in refuses paths that would escape `dest`.
        entry.unpack_in(dest)?;
    }
    top.ok_or_else(|| anyhow!("archive was empty"))
}

fn registry_file(paths: &Paths) -> PathBuf {
    paths.runners().join("installed.json")
}

/// Map of downloaded archive name -> extracted directory.
pub fn load_installed(paths: &Paths) -> HashMap<String, PathBuf> {
    let mut m: HashMap<String, PathBuf> = fs::read_to_string(registry_file(paths))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    m.retain(|_, p| p.is_dir());
    m
}

fn save_installed(paths: &Paths, m: &HashMap<String, PathBuf>) -> Result<()> {
    fs::write(registry_file(paths), serde_json::to_string_pretty(m)?)?;
    Ok(())
}

pub fn remove_installed(paths: &Paths, asset: &str) -> Result<()> {
    let mut reg = load_installed(paths);
    if let Some(dir) = reg.remove(asset) {
        let root = paths.runners();
        if dir.starts_with(&root) && dir != root && dir.parent() != Some(root.as_path()) {
            fs::remove_dir_all(&dir)?;
        } else {
            bail!("refusing to delete {}", dir.display());
        }
    }
    save_installed(paths, &reg)
}

pub fn human_size(b: u64) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", b)
    } else {
        format!("{:.1} {}", v, U[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Extract a local archive with play_killer's extractor:
    /// `PK_ARCHIVE=/path/x.tar.xz PK_DEST=/dir cargo test -- --ignored extract_local`
    #[test]
    #[ignore]
    fn extract_local() {
        let a = PathBuf::from(std::env::var("PK_ARCHIVE").unwrap());
        let d = PathBuf::from(std::env::var("PK_DEST").unwrap());
        fs::create_dir_all(&d).unwrap();
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        println!("top = {}", extract_archive(&a, &name, &d, |_| {}).unwrap());
    }

    /// Network test: `cargo test -- --ignored download_and_extract`
    #[test]
    #[ignore]
    fn download_and_extract() {
        let root = std::env::temp_dir().join(format!("pk-dl-test-{}", std::process::id()));
        std::env::set_var("PLAY_KILLER_HOME", &root);
        let paths = Paths::new().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let asset = Asset {
            tag: "10.0".into(),
            name: "wine-10.0-amd64.tar.xz".into(),
            url: "https://github.com/Kron4ek/Wine-Builds/releases/download/10.0/wine-10.0-amd64.tar.xz".into(),
            size: 0,
            published: String::new(),
        };
        let job = start(asset, RunnerKind::Wine, paths.clone(), tx);
        let mut last = String::new();
        loop {
            if let Ok(AppEvent::RunnerInstalled(_, res)) = rx.try_recv() {
                res.unwrap();
                break;
            }
            let g = job.lock().unwrap().clone();
            let s = format!("{:?} {:.0}%", g.stage, g.ratio() * 100.0);
            if s != last {
                println!("{}", s);
                last = s;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let reg = load_installed(&paths);
        let dir = reg.get("wine-10.0-amd64.tar.xz").unwrap();
        assert!(dir.join("bin/wine").is_file());
        let found = crate::runners::detect(&paths);
        assert!(found.iter().any(|r| r.name == "wine-10.0-amd64"));
        remove_installed(&paths, "wine-10.0-amd64.tar.xz").unwrap();
        assert!(!dir.exists());
        let _ = fs::remove_dir_all(root);
    }
}
