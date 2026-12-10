//! Settings and on-disk locations.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiMode {
    Desktop,
    TenFoot,
}

impl UiMode {
    pub fn label(self) -> &'static str {
        match self {
            UiMode::Desktop => "Desktop",
            UiMode::TenFoot => "10-foot (TV)",
        }
    }
    pub fn toggle(self) -> Self {
        match self {
            UiMode::Desktop => UiMode::TenFoot,
            UiMode::TenFoot => UiMode::Desktop,
        }
    }
}

/// The order games are listed in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Name,
    LastPlayed,
    Playtime,
    Added,
}

impl SortOrder {
    pub const ALL: [SortOrder; 4] = [
        SortOrder::Name,
        SortOrder::LastPlayed,
        SortOrder::Playtime,
        SortOrder::Added,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SortOrder::Name => "Name",
            SortOrder::LastPlayed => "Last played",
            SortOrder::Playtime => "Most played",
            SortOrder::Added => "Recently added",
        }
    }
    pub fn step(self, fwd: bool) -> SortOrder {
        let i = SortOrder::ALL.iter().position(|s| *s == self).unwrap_or(0);
        let n = SortOrder::ALL.len();
        SortOrder::ALL[if fwd { (i + 1) % n } else { (i + n - 1) % n }]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayStyle {
    Icons,
    Boxes,
}

impl DisplayStyle {
    pub fn label(self) -> &'static str {
        match self {
            DisplayStyle::Icons => "Icons + names",
            DisplayStyle::Boxes => "Game boxes",
        }
    }
    pub fn toggle(self) -> Self {
        match self {
            DisplayStyle::Icons => DisplayStyle::Boxes,
            DisplayStyle::Boxes => DisplayStyle::Icons,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageMode {
    /// Use imgcat / inline images when the terminal supports them, else ASCII.
    Auto,
    /// Always emit inline images (imgcat protocol).
    Imgcat,
    /// Always ASCII art.
    Ascii,
}

impl ImageMode {
    pub fn label(self) -> &'static str {
        match self {
            ImageMode::Auto => "Auto",
            ImageMode::Imgcat => "Force imgcat",
            ImageMode::Ascii => "ASCII art",
        }
    }
    pub fn next(self) -> Self {
        match self {
            ImageMode::Auto => ImageMode::Imgcat,
            ImageMode::Imgcat => ImageMode::Ascii,
            ImageMode::Ascii => ImageMode::Auto,
        }
    }
    pub fn prev(self) -> Self {
        self.next().next()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub default_ui_mode: UiMode,
    pub display_style: DisplayStyle,
    pub sort: SortOrder,
    pub theme: String,
    pub image_mode: ImageMode,
    pub proton_downloads: bool,
    pub steamgriddb: bool,
    pub steamgriddb_key: String,
    /// Look for a newer play_killer on GitHub once a day (off unless switched on).
    pub update_check: bool,
    /// When that last happened (Unix time).
    pub update_checked: u64,
    /// Fetch a cover from SteamGridDB for games added without one (needs the key).
    pub auto_covers: bool,
    pub controller: bool,
    /// Remap controllers in games using per-game profiles (virtual devices via uinput).
    pub ingame_remap: bool,
    /// The Guide button opens the in-game menu over games run through Gamescope (off unless
    /// switched on).
    pub ingame_menu: bool,
    /// Games started from the 10-foot UI run through Gamescope when it's installed.
    pub tenfoot_gamescope: bool,
    /// Runner pre-selected when adding a game (path of the runner).
    pub default_runner: Option<PathBuf>,
    /// Desktop UI: show the side menu (game list by category).
    pub sidebar: bool,
    /// Side-menu sections the user collapsed (category labels; everything is open by default).
    pub collapsed: Vec<String>,
    /// Where save backups go (None: `<data>/saves`).
    pub saves_dir: Option<PathBuf>,
    /// Automatic backups kept per game.
    pub saves_keep: usize,
    /// The folder game files were last picked from.
    pub rom_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            default_ui_mode: UiMode::Desktop,
            display_style: DisplayStyle::Icons,
            sort: SortOrder::Name,
            theme: "entropy".into(),
            image_mode: ImageMode::Auto,
            proton_downloads: false,
            steamgriddb: false,
            steamgriddb_key: String::new(),
            auto_covers: true,
            update_check: false,
            update_checked: 0,
            controller: true,
            ingame_remap: true,
            ingame_menu: false,
            tenfoot_gamescope: true,
            default_runner: None,
            sidebar: true,
            collapsed: Vec::new(),
            saves_dir: None,
            saves_keep: 10,
            rom_dir: None,
        }
    }
}

impl Settings {
    /// Reads the settings; a file that can't be read is kept as `settings.json.broken-<time>`
    /// (so saving the defaults doesn't lose it) and the defaults are used.
    pub fn load(paths: &Paths) -> Settings {
        let file = paths.settings_file();
        let Ok(text) = fs::read_to_string(&file) else {
            return Settings::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = fs::rename(
                &file,
                file.with_extension(format!("json.broken-{}", crate::library::now())),
            );
            Settings::default()
        })
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        fs::write(paths.settings_file(), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// All directories play_killer reads from / writes to.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Paths {
    pub fn new() -> Result<Paths> {
        // Portable mode: a `play_killer_data` folder next to the executable keeps everything there.
        let portable = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("play_killer_data")))
            .filter(|d| d.is_dir());
        if let Some(root) = std::env::var_os("PLAY_KILLER_HOME")
            .map(PathBuf::from)
            .or(portable)
        {
            return Paths::at(&root);
        }
        let p = {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            Paths {
                config: dirs::config_dir()
                    .unwrap_or_else(|| home.join(".config"))
                    .join("play_killer"),
                data: dirs::data_dir()
                    .unwrap_or_else(|| home.join(".local/share"))
                    .join("play_killer"),
                cache: dirs::cache_dir()
                    .unwrap_or_else(|| home.join(".cache"))
                    .join("play_killer"),
            }
        };
        p.create()?;
        Ok(p)
    }

    fn create(&self) -> Result<()> {
        for d in [
            self.config.clone(),
            self.runners_proton(),
            self.runners_wine(),
            self.prefixes(),
            self.covers(),
            self.icons(),
            self.logs(),
            self.downloads(),
            self.thumbs(),
        ] {
            fs::create_dir_all(d)?;
        }
        Ok(())
    }

    /// Everything under one folder (`PLAY_KILLER_HOME`, portable mode, tests).
    pub fn at(root: &std::path::Path) -> Result<Paths> {
        let p = Paths {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
        };
        p.create()?;
        Ok(p)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }
    pub fn library_file(&self) -> PathBuf {
        self.config.join("library.json")
    }
    pub fn runners(&self) -> PathBuf {
        self.data.join("runners")
    }
    pub fn runners_proton(&self) -> PathBuf {
        self.runners().join("proton")
    }
    pub fn runners_wine(&self) -> PathBuf {
        self.runners().join("wine")
    }
    pub fn prefixes(&self) -> PathBuf {
        self.data.join("prefixes")
    }
    pub fn covers(&self) -> PathBuf {
        self.data.join("covers")
    }
    pub fn icons(&self) -> PathBuf {
        self.data.join("icons")
    }
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
    /// Installed mods, one folder per game (see `mods.rs`).
    pub fn mods(&self) -> PathBuf {
        self.data.join("mods")
    }
    pub fn downloads(&self) -> PathBuf {
        self.cache.join("downloads")
    }
    pub fn thumbs(&self) -> PathBuf {
        self.cache.join("thumbs")
    }
}
