//! Application state and input handling.

use crate::config::{DisplayStyle, ImageMode, Paths, Settings, UiMode};
use crate::controller::{PadSignal, PadStatus};
use crate::controls::{self, Bind, Controls, PadInput, PresetEntry, KEY_SLOTS, PAD_SLOTS};
use crate::diagnose;
use crate::downloads::{self, Asset, JobHandle, SOURCES};
use crate::gamecfg::{GamePick, GameText};
use crate::images::{Images, Placement};
use crate::library::{self, Game, Library};
use crate::mapper::{self, Binding, Frame, GameProfile, Mapper, Out, PadState};
use crate::runners::{self, Runner, RunnerKind};
use crate::sgdb::{self, ImageKind, SgdbGame, SgdbImage};
use crate::theme::{self, Theme};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

/// Input from keyboard, mouse and controller, normalised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
    Play,
    Options,
    Proton,
    Add,
    ToggleUi,
    Sidebar,
    Quit,
    Search,
    Edit,
    Delete,
    Refresh,
    Cover,
    NextTab,
    PrevTab,
    PageUp,
    PageDown,
    Home,
    End,
    Tab,
    BackTab,
    Char(char),
    Backspace,
    ClearLine,
    Click(u16, u16),
    RightClick(u16, u16),
    ScrollUp(u16, u16),
    ScrollDown(u16, u16),
}

/// Clickable regions recorded while drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// A row of the Themes screen.
    ThemeRow(usize),
    Tile(usize),
    TopAdd,
    TopProton,
    TopSaves,
    TopOptions,
    TopSearch,
    Back,
    Play,
    Uninstall,
    Cover,
    OptionRow(usize),
    FormRow(usize),
    ListRow(usize),
    ModalButton(usize),
    Tab(usize),
    CtlBar(usize),
    CtlCell(usize, usize),
    CtlTune(usize),
    CtlTab(usize),
    IgBar(usize),
    IgSection(usize),
    IgCell(usize, usize),
    Profile,
    ViewLog,
    /// A row of the desktop side menu.
    SideRow(usize),
    /// The side menu's hide/show button.
    SideToggle,
    /// A 10-foot category tab (index into `shelves()`).
    ShelfTab(usize),
    /// Game page: the Proton/Wine options and Mods buttons, and an extra launch option.
    GameOpts,
    Mods,
    Saves,
    LaunchOpt(usize),
    /// A row of the Proton options or Mods page.
    PageRow(usize),
}

fn library_mtime(paths: &Paths) -> Option<std::time::SystemTime> {
    fs::metadata(paths.library_file()).ok()?.modified().ok()
}

/// How many games the "Recently played" shelf shows.
pub const RECENT_GAMES: usize = 12;

/// Results from background threads.
pub enum AppEvent {
    ReleasesFetched(usize, Result<Vec<Asset>, String>),
    RunnerInstalled(String, Result<(), String>),
    GameExited {
        id: String,
        secs: u64,
        code: Option<i32>,
    },
    InstallerExited {
        draft: Box<Game>,
        code: Option<i32>,
        secs: u64,
    },
    SgdbSearch(String, Result<Vec<SgdbGame>, String>),
    SgdbImages(String, ImageKind, Result<Vec<SgdbImage>, String>),
    SgdbThumb(String, Result<PathBuf, String>),
    SgdbApplied {
        game_id: String,
        kind: ImageKind,
        result: Result<PathBuf, String>,
    },
    AutoCover {
        game_id: String,
        result: Result<Option<PathBuf>, String>,
    },
    /// The update check's answer; `manual` when the user just switched it on.
    UpdateChecked {
        result: Result<Option<crate::update::Release>, String>,
        manual: bool,
    },
    MapperStatus {
        game_id: String,
        result: Result<String, String>,
    },
    /// The mapper's stdin, to tell it when the in-game menu opens and closes.
    MapperStdin(String, std::process::ChildStdin),
    /// A controller input the mapper passed on for the in-game menu.
    MenuPad(String, PadSignal),
    /// A game's in-game menu overlay (running inside Gamescope) connected.
    OverlayConnected(String, std::os::unix::net::UnixStream),
    LaunchFailed {
        game_id: String,
        error: String,
        installer: bool,
    },
    RunnerSizes(Vec<(PathBuf, u64)>),
    RunnerRemoved {
        name: String,
        result: Result<(), String>,
    },
    /// A game/installer process started (its process group, for Stop).
    Started {
        id: String,
        pgid: i32,
    },
    /// A mod archive or folder was unpacked into the store, ready to install.
    ModStaged {
        game_id: String,
        result: Result<crate::mods::Staged, String>,
    },
    /// Save folders found by comparing the prefix before and after playing.
    SavesFound {
        game_id: String,
        dirs: Vec<PathBuf>,
    },
    /// A save backup / restore finished (game None: all games).
    SavesDone {
        game_id: Option<String>,
        result: Result<String, String>,
        quiet: bool,
    },
    /// A mod job (install, switch on/off, reorder, remove) finished.
    ModsDone {
        game_id: String,
        result: Result<String, String>,
    },
    /// Background step status (e.g. creating a prefix); None clears it.
    Busy {
        id: String,
        label: Option<String>,
    },
}

/// Which games the library grid shows: everything, one category, or the uncategorized ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Shelf {
    #[default]
    All,
    /// Games played before, most recent first.
    Recent,
    Cat(String),
    Uncategorized,
    /// Games the user hid.
    Hidden,
}

impl Shelf {
    pub fn label(&self) -> String {
        match self {
            Shelf::All => "All games".into(),
            Shelf::Recent => "Recently played".into(),
            Shelf::Cat(c) => c.clone(),
            Shelf::Uncategorized => "Uncategorized".into(),
            Shelf::Hidden => "Hidden".into(),
        }
    }
    /// Key used for the side menu's collapsed list.
    pub fn key(&self) -> String {
        match self {
            Shelf::All => "\u{1}all".into(),
            Shelf::Recent => "\u{1}recent".into(),
            Shelf::Cat(c) => c.to_lowercase(),
            Shelf::Uncategorized => "\u{1}uncategorized".into(),
            Shelf::Hidden => "\u{1}hidden".into(),
        }
    }
}

/// One line of the desktop side menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideRow {
    /// A section header: the shelf it shows, its game count, and whether it has games listed
    /// under it that can be collapsed.
    Header {
        shelf: Shelf,
        count: usize,
        collapsible: bool,
    },
    /// A game (library index) listed under a section.
    Game { shelf: Shelf, index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Library,
    Details,
    Form,
    Proton,
    Covers,
    Controls,
    /// A game's Proton (or Wine) options.
    GameOpts,
    /// A game's mod tools.
    Mods,
    /// Every game's saves and backups.
    Saves,
    /// One game's save locations and backups.
    GameSaves,
    /// Choosing and editing colour themes.
    Themes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptRow {
    UiMode,
    Display,
    Sort,
    Sidebar,
    Categories,
    Theme,
    Themes,
    Images,
    ProtonDl,
    Sgdb,
    SgdbKey,
    SgdbAuto,
    SgdbFetch,
    Updates,
    Controller,
    Controls,
    IngameMenu,
    TenfootGamescope,
    Runners,
    DefaultRunner,
    Rescan,
    Close,
}

// ---------------------------------------------------------------- form

pub const F_NAME: usize = 0;
pub const F_TYPE: usize = 1;
pub const F_PATH: usize = 2;
pub const F_RUNNER: usize = 3;
pub const F_PREFIX: usize = 4;
pub const F_ARGS: usize = 5;
pub const F_DESC: usize = 6;
pub const F_ICON: usize = 7;
pub const F_CATS: usize = 8;
pub const F_SAVE: usize = 9;
pub const F_CANCEL: usize = 10;
pub const F_ROM: usize = 11;
pub const F_SCAN: usize = 12;
/// The form's rows, top to bottom.
pub const FORM_ORDER: [usize; 13] = [
    F_NAME, F_TYPE, F_PATH, F_RUNNER, F_PREFIX, F_ROM, F_SCAN, F_ARGS, F_DESC, F_ICON, F_CATS,
    F_SAVE, F_CANCEL,
];

#[derive(Debug, Clone, Default)]
pub struct Form {
    pub editing: Option<String>,
    pub name: String,
    pub installer: bool,
    pub path: String,
    pub runner: usize,
    pub prefix: String,
    pub args: String,
    /// For an emulator: the game file it starts.
    pub rom: String,
    pub description: String,
    pub icon: String,
    /// Category labels the game is filed under.
    pub categories: Vec<String>,
    pub focus: usize,
}

impl Form {
    pub fn is_text(i: usize) -> bool {
        matches!(
            i,
            F_NAME | F_PATH | F_PREFIX | F_ARGS | F_DESC | F_ICON | F_ROM
        )
    }
    fn field_mut(&mut self, i: usize) -> Option<&mut String> {
        Some(match i {
            F_NAME => &mut self.name,
            F_PATH => &mut self.path,
            F_PREFIX => &mut self.prefix,
            F_ARGS => &mut self.args,
            F_ROM => &mut self.rom,
            F_DESC => &mut self.description,
            F_ICON => &mut self.icon,
            _ => return None,
        })
    }
}

// ---------------------------------------------------------------- modals

#[derive(Debug, Clone)]
pub enum PickTarget {
    FormPath,
    /// An emulator's game file.
    FormRom,
    /// A folder of games to add at once.
    RomFolder,
    FormIcon,
    FormPrefix,
    InstalledExe(Box<Game>),
    Game(GamePick),
}

#[derive(Debug, Clone)]
pub struct FilePicker {
    pub dir: PathBuf,
    pub entries: Vec<(String, PathBuf, bool)>,
    pub sel: usize,
    pub target: PickTarget,
    pub exts: &'static [&'static str],
    pub dirs_only: bool,
}

impl FilePicker {
    pub fn new(
        dir: PathBuf,
        target: PickTarget,
        exts: &'static [&'static str],
        dirs_only: bool,
    ) -> Self {
        let mut fp = FilePicker {
            dir,
            entries: vec![],
            sel: 0,
            target,
            exts,
            dirs_only,
        };
        fp.refresh();
        fp
    }

    pub fn refresh(&mut self) {
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for e in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            if p.is_dir() {
                dirs.push((format!("{}/", name), p, true));
            } else if !self.dirs_only {
                let lower = name.to_lowercase();
                if self.exts.is_empty() || self.exts.iter().any(|x| lower.ends_with(x)) {
                    files.push((name, p, false));
                }
            }
        }
        dirs.sort_by_key(|d| d.0.to_lowercase());
        files.sort_by_key(|f| f.0.to_lowercase());
        self.entries.clear();
        if let Some(parent) = self.dir.parent() {
            self.entries
                .push(("../".into(), parent.to_path_buf(), true));
        }
        self.entries.extend(dirs);
        self.entries.extend(files);
        self.sel = self.sel.min(self.entries.len().saturating_sub(1));
    }

    pub fn enter(&mut self, dir: PathBuf) {
        let came_from = self.dir.clone();
        self.dir = dir;
        self.sel = 0;
        self.refresh();
        if let Some(i) = self
            .entries
            .iter()
            .position(|e| e.1 == came_from && e.0 != "../")
        {
            self.sel = i;
        } else if self.entries.len() > 1 && self.entries[0].0 == "../" {
            self.sel = 1;
        }
    }
}

#[derive(Debug, Clone)]
pub enum ConfirmKind {
    Uninstall {
        id: String,
        can_delete_prefix: bool,
    },
    RemoveRunner(String),
    DeletePreset(String),
    DeleteTheme(String),
    DeleteRunner {
        name: String,
        root: PathBuf,
        games: Vec<String>,
    },
    /// Downloading a build for a different CPU than this PC.
    DownloadForeign(Box<Asset>),
    /// What to do with an entry on a game's Proton options / Mods page (the controller's way
    /// to edit or remove one).
    PageEntry(crate::gamecfg::PageRow),
    /// Restoring a save backup.
    RestoreSave {
        game_id: String,
        path: PathBuf,
        when: String,
    },
    /// Deleting a save backup.
    DeleteBackup {
        game_id: String,
        path: PathBuf,
        when: String,
    },
    /// Uninstalling a mod from a game.
    RemoveMod {
        game_id: String,
        index: usize,
        name: String,
    },
    /// Deleting a category label (its games stay). `pick` is the category popup's state.
    DeleteCategory {
        name: String,
        pick: Option<Vec<String>>,
    },
}

#[derive(Debug, Clone)]
pub enum TextTarget {
    SgdbKey,
    SgdbSearch,
    PresetName,
    /// A new category label, then back to the category popup.
    NewCategory {
        pick: Option<Vec<String>>,
    },
    /// Renaming a category label, then back to the category popup.
    RenameCategory {
        old: String,
        pick: Option<Vec<String>>,
        sel: usize,
    },
    /// Text typed on a game's Proton options or Mods page.
    Game(GameText),
    /// Text typed on the Themes screen.
    Theme(crate::themecfg::ThemeText),
}

#[derive(Debug, Clone)]
pub enum Modal {
    Options,
    FilePicker(FilePicker),
    Confirm {
        kind: ConfirmKind,
        sel: usize,
    },
    ExePick {
        draft: Box<Game>,
        candidates: Vec<PathBuf>,
        sel: usize,
    },
    /// Linux programs found on this computer, for the add-game form (+ "Browse…" last).
    AppPick {
        found: Vec<crate::native::Found>,
        sel: usize,
    },
    /// Games found in a folder, to add as one entry each (row 0 adds them, row 1 is the
    /// category switch, then one row per game).
    RomScan {
        emulator: &'static crate::native::Emulator,
        games: Vec<crate::roms::RomGame>,
        picked: Vec<bool>,
        category: bool,
        sel: usize,
    },
    Message {
        title: String,
        text: String,
        error: bool,
    },
    TextEdit {
        title: String,
        value: String,
        target: TextTarget,
        secret: bool,
    },
    PresetPick {
        entries: Vec<PresetEntry>,
        sel: usize,
    },
    /// Choose what a binding outputs (type to filter, Tab/X to combine several).
    OutPick {
        target: BindRef,
        filter: String,
        sel: usize,
        checked: Vec<Out>,
    },
    /// Choose which profile to edit: global default or a game.
    ProfilePick {
        entries: Vec<(Option<String>, String, bool)>,
        sel: usize,
    },
    TemplatePick {
        sel: usize,
    },
    /// Category labels: pick the ones a game is filed under (`pick` = checked labels, from the
    /// game form), or manage them (rename, delete, reorder) when `pick` is None.
    Categories {
        pick: Option<Vec<String>>,
        sel: usize,
    },
    /// Confirm installing an unpacked mod; `strip` skips the archive's single top folder.
    ModInstall {
        game_id: String,
        staged: crate::mods::Staged,
        strip: bool,
        sel: usize,
    },
    /// winetricks runtimes to install into a game's prefix (`checked` per `gamecfg::RUNTIMES`).
    Runtimes {
        id: String,
        checked: Vec<bool>,
        sel: usize,
    },
}

impl Modal {
    pub fn confirm_buttons(kind: &ConfirmKind) -> Vec<&'static str> {
        match kind {
            ConfirmKind::Uninstall {
                can_delete_prefix: true,
                ..
            } => {
                vec!["Remove from library", "Remove + delete prefix", "Cancel"]
            }
            ConfirmKind::Uninstall { .. } => vec!["Remove from library", "Cancel"],
            ConfirmKind::RemoveRunner(_)
            | ConfirmKind::DeletePreset(_)
            | ConfirmKind::DeleteTheme(_)
            | ConfirmKind::DeleteCategory { .. }
            | ConfirmKind::DeleteRunner { .. } => vec!["Delete", "Cancel"],
            ConfirmKind::DownloadForeign(_) => vec!["Download anyway", "Cancel"],
            ConfirmKind::PageEntry(crate::gamecfg::PageRow::Env(_)) => {
                vec!["Edit", "Remove", "Cancel"]
            }
            ConfirmKind::PageEntry(crate::gamecfg::PageRow::Launch(_)) => {
                vec!["Arguments", "Rename", "Remove", "Cancel"]
            }
            ConfirmKind::PageEntry(crate::gamecfg::PageRow::Mod(_)) => {
                vec!["Move up", "Move down", "Rename", "Remove", "Cancel"]
            }
            ConfirmKind::PageEntry(crate::gamecfg::PageRow::SaveLoc(_)) => {
                vec!["Open folder", "Remove", "Cancel"]
            }
            ConfirmKind::PageEntry(crate::gamecfg::PageRow::Backup(_)) => {
                vec!["Restore", "Delete", "Cancel"]
            }
            ConfirmKind::PageEntry(_) => vec!["Remove", "Cancel"],
            ConfirmKind::RestoreSave { .. } => vec!["Restore", "Cancel"],
            ConfirmKind::DeleteBackup { .. } => vec!["Delete", "Cancel"],
            ConfirmKind::RemoveMod { .. } => vec!["Remove", "Cancel"],
        }
    }
}

// ---------------------------------------------------------------- proton / covers

pub struct ProtonState {
    pub tab: usize,
    pub sel: usize,
    pub lists: Vec<Option<Result<Vec<Asset>, String>>>,
    pub fetching: Vec<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverStage {
    Games,
    Images,
}

pub struct CoverPicker {
    pub game_id: String,
    pub term: String,
    pub stage: CoverStage,
    pub kind: ImageKind,
    pub games: Vec<SgdbGame>,
    pub chosen: Option<SgdbGame>,
    pub images: Vec<SgdbImage>,
    pub sel: usize,
    pub game_sel: usize,
    pub loading: bool,
    pub applying: bool,
    pub error: Option<String>,
    pub thumbs: HashMap<String, PathBuf>,
    pub pending: HashSet<String>,
}

// ---------------------------------------------------------------- controls screen

/// Focus inside the controls screen: preset bar, mapping table (row, column) or tuning list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtlFocus {
    Bar(usize),
    Table(usize, usize),
    Tune(usize),
}

pub const CTL_BAR: [&str; 4] = ["Presets ▾", "Save as…", "Delete preset", "Reset"];
pub const CTL_COLS: usize = KEY_SLOTS + PAD_SLOTS;
pub const TUNE_ROWS: usize = 9;

#[derive(Debug, Clone, Copy)]
pub struct Capture {
    pub row: usize,
    pub col: usize,
    pub started: Instant,
}

pub const CAPTURE_SECS: u64 = 5;

// ---------------------------------------------------------------- in-game controls tab

pub const IG_SECTIONS: [&str; 4] = ["Buttons", "Sticks & triggers", "Trackpads", "Gyro"];
pub const IG_BAR_LEN: usize = 6;
pub const DIRS: [&str; 4] = ["Up", "Down", "Left", "Right"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgFocus {
    Bar(usize),
    Sections(usize),
    Row(usize, usize),
}

/// Where a binding lives inside a game profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindRef {
    Button(PadInput),
    Shift(PadInput),
    StickDir(usize, usize),
    TrigSoft(usize),
    TrigFull(usize),
    TouchDir(usize, usize),
}

/// One editable row of the in-game tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgRow {
    ShiftButton,
    Button(PadInput),
    StickMode(usize),
    StickDz(usize),
    StickSens(usize),
    StickCurve(usize),
    StickInvert(usize),
    StickDir(usize, usize),
    TrigMode(usize),
    TrigThr(usize),
    TrigSoft(usize),
    TrigFull(usize),
    TouchMode(usize),
    TouchSens(usize),
    TouchDir(usize, usize),
    GyroAct,
    GyroButton,
    GyroOut,
    GyroSensX,
    GyroSensY,
    GyroAxis,
    GyroInvX,
    GyroInvY,
    GyroDz,
}

impl IgRow {
    pub fn bind(self) -> Option<BindRef> {
        Some(match self {
            IgRow::StickDir(s, d) => BindRef::StickDir(s, d),
            IgRow::TrigSoft(s) => BindRef::TrigSoft(s),
            IgRow::TrigFull(s) => BindRef::TrigFull(s),
            IgRow::TouchDir(p, d) => BindRef::TouchDir(p, d),
            IgRow::Button(p) => BindRef::Button(p),
            _ => return None,
        })
    }
}

fn binding_mut(p: &mut GameProfile, r: BindRef) -> &mut Binding {
    match r {
        BindRef::Button(b) => p.buttons.entry(b).or_default(),
        BindRef::Shift(b) => p.shift.entry(b).or_default(),
        BindRef::StickDir(s, d) => &mut p.sticks[s].dirs[d],
        BindRef::TrigSoft(s) => &mut p.triggers[s].soft,
        BindRef::TrigFull(s) => &mut p.triggers[s].full,
        BindRef::TouchDir(t, d) => &mut p.touch[t].dirs[d],
    }
}

pub fn binding_of(p: &GameProfile, r: BindRef) -> Binding {
    match r {
        BindRef::Button(b) => p.buttons.get(&b).cloned().unwrap_or_default(),
        BindRef::Shift(b) => p.shift.get(&b).cloned().unwrap_or_default(),
        BindRef::StickDir(s, d) => p.sticks[s].dirs[d].clone(),
        BindRef::TrigSoft(s) => p.triggers[s].soft.clone(),
        BindRef::TrigFull(s) => p.triggers[s].full.clone(),
        BindRef::TouchDir(t, d) => p.touch[t].dirs[d].clone(),
    }
}

fn cycle<T: Copy + PartialEq>(all: &[T], cur: T, fwd: bool) -> T {
    let n = all.len();
    let i = all.iter().position(|x| *x == cur).unwrap_or(0);
    all[if fwd { (i + 1) % n } else { (i + n - 1) % n }]
}

/// Ids for the virtual Xbox pad, avoiding a clash with a real pad that has the same ids.
pub fn virtual_ids(real: &[(u16, u16)]) -> (u16, u16) {
    [(0x045e, 0x028e), (0x045e, 0x02ea), (0x045e, 0x02d1)]
        .into_iter()
        .find(|id| !real.contains(id))
        .unwrap_or((0x045e, 0x028e))
}

/// Picker entries for the output chooser: (output or None for "clear", label).
pub fn out_items(filter: &str) -> Vec<(Option<Out>, String)> {
    let f = filter.to_lowercase();
    let mut v = vec![(None, "— None (clear) —".to_string())];
    for o in mapper::all_outputs() {
        let label = match &o {
            Out::Key(k) => format!("Key {}", k),
            other => other.label(),
        };
        if f.is_empty() || label.to_lowercase().contains(&f) {
            v.push((Some(o), label));
        }
    }
    if !f.is_empty() {
        v.retain(|(o, _)| o.is_some());
    }
    v
}

// ---------------------------------------------------------------- launching

/// A command ready to run plus what's needed to explain a failure.
pub struct Prepared {
    pub cmd: std::process::Command,
    pub log: PathBuf,
    pub warnings: Vec<diagnose::Problem>,
    /// First-run Wine prefix setup (`wineboot --init`), run with a time limit before `cmd`.
    pub init: Option<std::process::Command>,
    pub ws: Option<WsKill>,
    /// Proton program started directly (`runinprefix`), not through Proton's steam.exe helper.
    pub direct: bool,
    /// Where the in-game menu's overlay helper connects (games run through Gamescope).
    pub overlay: Option<PathBuf>,
}

/// How to stop every Wine process of a prefix (`wineserver -k`).
#[derive(Debug, Clone)]
pub struct WsKill {
    pub bin: PathBuf,
    pub prefix: PathBuf,
}

impl WsKill {
    pub fn kill(&self) {
        let _ = std::process::Command::new(&self.bin)
            .arg("-k")
            .env("WINEPREFIX", &self.prefix)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Time allowed for creating a new Wine prefix before it's treated as hung
/// (PLAY_KILLER_PREFIX_TIMEOUT=<seconds> overrides it).
pub fn prefix_init_timeout() -> Duration {
    let secs = std::env::var("PLAY_KILLER_PREFIX_TIMEOUT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(240);
    Duration::from_secs(secs)
}

/// Start `cmd` in its own process group (so Stop can end everything it spawns) and report it.
pub(crate) fn spawn_tracked(
    cmd: &mut std::process::Command,
    id: &str,
    tx: &Sender<AppEvent>,
) -> std::io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    let child = cmd.spawn()?;
    let _ = tx.send(AppEvent::Started {
        id: id.to_string(),
        pgid: child.id() as i32,
    });
    Ok(child)
}

/// Run first-time prefix setup with a time limit. Err carries an explanation.
#[allow(clippy::too_many_arguments)]
fn run_prefix_init(
    init: Option<std::process::Command>,
    id: &str,
    tx: &Sender<AppEvent>,
    ws: &Option<WsKill>,
    log: &Path,
    kind: RunnerKind,
    prefix: &Path,
    ia32: Option<bool>,
    needs32: bool,
) -> Result<(), String> {
    let Some(mut init) = init else { return Ok(()) };
    let _ = tx.send(AppEvent::Busy {
        id: id.to_string(),
        label: Some("Creating the Wine prefix (first run)".into()),
    });
    let done = |tx: &Sender<AppEvent>| {
        let _ = tx.send(AppEvent::Busy {
            id: id.to_string(),
            label: None,
        });
    };
    let mut child = match spawn_tracked(&mut init, id, tx) {
        Ok(c) => c,
        Err(e) => {
            done(tx);
            let program = PathBuf::from(init.get_program());
            return Err(diagnose::describe(&[diagnose::explain_spawn(
                &e, &program, kind,
            )]));
        }
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                done(tx);
                let ready = match kind {
                    RunnerKind::Proton => runners::proton_prefix_ready(prefix),
                    RunnerKind::Wine => prefix.join("system.reg").exists(),
                    RunnerKind::Native => true,
                };
                if status.success() || ready {
                    return Ok(());
                }
                let text = fs::read(log)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                let mut problems = diagnose::explain(status.code(), &text, kind, prefix, ia32);
                problems.insert(0, diagnose::Problem {
                    severity: diagnose::Severity::Error,
                    what: format!("Creating the Wine prefix failed (wineboot exit code {})", status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into())),
                    fix: "See below. Deleting the half-made prefix folder and trying another Wine build usually helps.".into(),
                });
                return Err(failure_text(&problems, log));
            }
            Ok(None) if start.elapsed() > prefix_init_timeout() => {
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                if let Some(w) = ws {
                    w.kill();
                }
                done(tx);
                let mut problems = Vec::new();
                if ia32 == Some(false) && needs32 {
                    problems.push(diagnose::ia32_problem(diagnose::Severity::Error));
                }
                problems.push(diagnose::Problem {
                    severity: diagnose::Severity::Error,
                    what: format!("Creating the Wine prefix didn't finish within {}, so play_killer stopped it", {
                        let t = prefix_init_timeout().as_secs();
                        if t >= 120 { format!("{} minutes", t / 60) } else { format!("{} seconds", t) }
                    }),
                    fix: format!(
                        "This Wine build appears to hang on your system. Try 'System wine' ({}) or a Kron4ek '…-wow64' build (press E to change the runner), then delete the half-made prefix: rm -rf '{}'",
                        crate::distro::install(&[crate::distro::Pkg::Wine]),
                        prefix.display()
                    ),
                });
                return Err(failure_text(&problems, log));
            }
            Ok(None) => thread::sleep(Duration::from_millis(250)),
            Err(e) => {
                done(tx);
                return Err(format!("Couldn't watch the prefix setup: {}", e));
            }
        }
    }
}

/// The wineserver binary and WINEPREFIX that control a game's Wine processes.
pub fn wineserver_for(g: &Game) -> Option<WsKill> {
    match g.runner_kind {
        RunnerKind::Native => None,
        RunnerKind::Wine => {
            let local = g
                .runner
                .parent()
                .map(|d| d.join("wineserver"))
                .filter(|p| p.is_file());
            local
                .or_else(|| runners::which("wineserver"))
                .map(|bin| WsKill {
                    bin,
                    prefix: g.prefix.clone(),
                })
        }
        RunnerKind::Proton => diagnose::proton_wine(&g.runner)
            .and_then(|w| w.parent().map(|d| d.join("wineserver")))
            .filter(|p| p.is_file())
            .map(|bin| WsKill {
                bin,
                prefix: g.prefix.join("pfx"),
            }),
    }
}

/// Problems + log location + last log lines, for a message box.
pub fn failure_text(problems: &[diagnose::Problem], log: &Path) -> String {
    let mut msg = diagnose::describe(problems);
    msg.push_str(&format!("\n\nFull log: {}", log.display()));
    let tail = diagnose::log_tail(log, 9);
    if !tail.is_empty() {
        msg.push_str("\nLast lines:\n");
        for l in tail {
            msg.push_str(&format!("  {}\n", l));
        }
    }
    msg
}

/// Kept for each running game/installer so a quick failure can be explained.
#[derive(Debug, Clone)]
pub struct RunInfo {
    pub log: PathBuf,
    pub warnings: Vec<diagnose::Problem>,
    pub kind: RunnerKind,
    pub prefix: PathBuf,
    pub ws: Option<WsKill>,
    pub direct: bool,
    /// What was started (to start the same thing again).
    pub run: Run,
}

/// What to start for a game: the game itself, one of its extra launch options, or a tool in
/// its prefix (winecfg, a mod manager, a patch…). Tools don't count as playtime.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Run {
    #[default]
    Game,
    Option(usize),
    Tool {
        exe: PathBuf,
        args: String,
        label: String,
    },
}

// ---------------------------------------------------------------- app

pub struct App {
    pub paths: Paths,
    pub settings: Settings,
    pub theme: Theme,
    pub library: Library,
    pub runners: Vec<Runner>,
    pub ui_mode: UiMode,
    pub screen: Screen,
    pub modal: Option<Modal>,
    /// The category the library grid shows (side menu in desktop mode, tabs in 10-foot mode).
    pub shelf: Shelf,
    /// Desktop: keyboard/controller focus is in the side menu (else in the grid).
    pub side_focus: bool,
    /// Desktop: highlighted row of the side menu, and its first visible row.
    pub side_sel: usize,
    pub side_scroll: usize,

    pub sel: usize,
    pub grid_scroll: usize,
    pub grid_cols: usize,
    pub grid_rows_vis: usize,
    pub top_focus: Option<usize>,
    pub filter: String,
    pub searching: bool,

    pub detail_id: String,
    pub detail_sel: usize,
    /// Columns of the game page's small buttons (set while drawing).
    pub detail_cols: usize,
    /// Highlighted row of the Proton options / Mods page.
    pub page_sel: usize,
    /// Mod-loader DLLs next to the game shown on the Mods page.
    pub page_loaders: Vec<String>,
    /// The Mods page's game's installed mods (reloaded after each mod job).
    pub page_mods: crate::mods::ModList,
    /// A mod job running in the background: (game id, what it's doing).
    pub mod_job: Option<(String, String)>,
    /// A save backup or restore running in the background: what it's doing.
    pub save_job: Option<String>,
    /// Save locations (with sizes) and backups of the games shown on the Saves screens.
    pub save_info: HashMap<String, crate::savescfg::SaveInfo>,
    /// Where Back on a game's Saves page goes: its game page or the Saves screen.
    pub saves_return: Screen,
    /// Themes screen: selected row, and the screen to go back to.
    pub theme_sel: usize,
    pub theme_return: Screen,
    pub form: Form,
    pub options_sel: usize,
    pub proton: ProtonState,
    pub covers: Option<CoverPicker>,
    /// A newer play_killer the update check found.
    pub update: Option<crate::update::Release>,
    /// The library is from a newer version or couldn't be opened: never save it.
    library_read_only: bool,
    /// The library file was backed up this session (before the first change).
    library_backed_up: bool,
    /// When the library file last changed, as far as this session knows.
    library_mtime: Option<std::time::SystemTime>,
    library_checked: Instant,
    /// Games waiting for an automatic cover, fetched one at a time.
    cover_queue: VecDeque<String>,
    cover_busy: bool,
    /// A "fetch missing covers" run: (covers found, games looked up, games to look up).
    cover_run: Option<(usize, usize, usize)>,
    pub jobs: Vec<JobHandle>,
    pub installed: HashMap<String, PathBuf>,
    pub running: HashMap<String, Instant>,
    pub installing: Option<String>,
    pub toast: Option<(String, Instant, bool)>,
    pub controller_info: Option<String>,
    pub controls: Controls,
    pub ctl_focus: CtlFocus,
    pub capture: Option<Capture>,
    pub ctl_return: Screen,
    pub pad_status: PadStatus,
    pub last_pad: Option<(PadInput, Instant)>,
    /// The on-screen keyboard, while shown under a text box.
    pub osk: Option<crate::osk::Osk>,
    pub last_key: Option<(String, Instant)>,
    /// Set when SDL must be re-initialised (e.g. Steam Controller HIDAPI toggled).
    pub controller_restart: bool,
    /// The launcher releases the controller while the in-game mapper owns it.
    pub controller_suspended: bool,
    pub mapper_game: Option<String>,
    /// The running mapper's stdin (when the in-game menu is on).
    pub mapper_stdin: Option<std::process::ChildStdin>,
    /// Overlay helpers of games running through Gamescope, by game.
    pub overlays: HashMap<String, std::os::unix::net::UnixStream>,
    /// The in-game menu, while open.
    pub guide_menu: Option<crate::ingame::Menu>,
    pub run_info: HashMap<String, RunInfo>,
    /// Scroll offset of the open message box.
    pub message_scroll: u16,
    /// Can this kernel run 32-bit programs? (probed once, lazily)
    pub ia32: Option<Option<bool>>,
    /// Process groups of running games/installers, for Stop.
    pub pgids: HashMap<String, i32>,
    pub stopping: HashSet<String>,
    /// Games whose prefix is running a tool (winecfg, winetricks…) rather than the game.
    pub tool_runs: HashMap<String, String>,
    pub busy: HashMap<String, (String, Instant)>,
    pub installing_id: Option<String>,
    /// Disk usage of installed runners (filled in the background).
    pub runner_sizes: HashMap<PathBuf, u64>,
    pub removing_runner: Option<String>,
    pub pad_state: PadState,
    /// 0 = launcher menu controls, 1 = in-game controls.
    pub ctl_tab: usize,
    pub ig_target: Option<String>,
    pub ig_profile: GameProfile,
    pub ig_section: usize,
    pub ig_focus: IgFocus,
    pub ig_preview: Mapper,
    pub ig_frame: Frame,
    pub ig_mouse_rate: (f32, f32),
    pub ig_wheel_at: Option<(i32, Instant)>,
    ig_last: Instant,

    pub hits: Vec<(Rect, Hit)>,
    pub modal_hits_from: usize,
    pub placements: Vec<Placement>,
    pub occluder: Option<Rect>,
    pub images: Images,

    pub tx: Sender<AppEvent>,
    pub quit: bool,
}

/// Index of the "Installed" tab on the Wine & Proton screen (after the download sources).
pub const INSTALLED_TAB: usize = SOURCES.len();

pub const EXE_EXTS: &[&str] = &[".exe", ".msi", ".bat", ".lnk"];
pub const IMG_EXTS: &[&str] = &[".png", ".jpg", ".jpeg", ".webp", ".ico", ".bmp", ".gif"];

impl App {
    pub fn new(paths: Paths, tx: Sender<AppEvent>) -> App {
        let settings = Settings::load(&paths);
        let loaded = Library::load(&paths);
        let library = loaded.library;
        let library_mtime = library_mtime(&paths);
        let runners = runners::detect(&paths);
        let installed = downloads::load_installed(&paths);
        let images = Images::new(settings.image_mode, paths.cache.clone());
        let mut app = App {
            theme: theme::by_name(&settings.theme),
            ui_mode: settings.default_ui_mode,
            shelf: Shelf::All,
            side_focus: false,
            side_sel: 0,
            side_scroll: 0,
            settings,
            library,
            runners,
            screen: Screen::Library,
            modal: None,
            sel: 0,
            grid_scroll: 0,
            grid_cols: 1,
            grid_rows_vis: 1,
            top_focus: None,
            filter: String::new(),
            searching: false,
            detail_id: String::new(),
            detail_sel: 0,
            detail_cols: 1,
            page_sel: 0,
            page_loaders: Vec::new(),
            page_mods: Default::default(),
            mod_job: None,
            save_job: None,
            save_info: HashMap::new(),
            saves_return: Screen::Details,
            theme_sel: 0,
            theme_return: Screen::Library,
            form: Form::default(),
            options_sel: 0,
            proton: ProtonState {
                tab: 0,
                sel: 0,
                lists: SOURCES.iter().map(|_| None).collect(),
                fetching: SOURCES.iter().map(|_| false).collect(),
            },
            covers: None,
            osk: None,
            update: None,
            library_read_only: loaded.read_only,
            library_backed_up: false,
            library_mtime,
            library_checked: Instant::now(),
            cover_queue: VecDeque::new(),
            cover_busy: false,
            cover_run: None,
            jobs: Vec::new(),
            installed,
            running: HashMap::new(),
            installing: None,
            toast: None,
            controller_info: None,
            controls: Controls::load(&paths),
            ctl_focus: CtlFocus::Table(0, 0),
            capture: None,
            ctl_return: Screen::Library,
            pad_status: PadStatus::default(),
            last_pad: None,
            last_key: None,
            controller_restart: false,
            controller_suspended: false,
            mapper_stdin: None,
            overlays: HashMap::new(),
            guide_menu: None,
            mapper_game: None,
            run_info: HashMap::new(),
            message_scroll: 0,
            ia32: None,
            pgids: HashMap::new(),
            stopping: HashSet::new(),
            tool_runs: HashMap::new(),
            busy: HashMap::new(),
            installing_id: None,
            runner_sizes: HashMap::new(),
            removing_runner: None,
            pad_state: PadState::default(),
            ctl_tab: 0,
            ig_target: None,
            ig_profile: GameProfile::default(),
            ig_section: 0,
            ig_focus: IgFocus::Row(0, 0),
            ig_preview: Mapper::new(GameProfile::default()),
            ig_frame: Frame::default(),
            ig_mouse_rate: (0.0, 0.0),
            ig_wheel_at: None,
            ig_last: Instant::now(),
            hits: Vec::new(),
            modal_hits_from: usize::MAX,
            placements: Vec::new(),
            occluder: None,
            images,
            paths,
            tx,
            quit: false,
        };
        if let Some(n) = loaded.note {
            app.error("Your library", n);
        }
        app
    }

    // ------------------------------------------------------------ helpers

    pub fn tenfoot(&self) -> bool {
        self.ui_mode == UiMode::TenFoot
    }

    /// Library indexes the grid shows: the current shelf, narrowed by the search text.
    pub fn visible(&self) -> Vec<usize> {
        self.shelf_games(&self.shelf)
    }

    /// Library indexes on a shelf that match the search text.
    pub fn shelf_games(&self, shelf: &Shelf) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        let mut v: Vec<usize> = self
            .library
            .games
            .iter()
            .enumerate()
            .filter(|(_, g)| g.hidden == (*shelf == Shelf::Hidden))
            .filter(|(_, g)| match shelf {
                Shelf::All | Shelf::Hidden => true,
                Shelf::Recent => g.last_played.is_some(),
                Shelf::Cat(c) => g.categories.iter().any(|x| x.eq_ignore_ascii_case(c)),
                Shelf::Uncategorized => g.categories.is_empty(),
            })
            .filter(|(_, g)| f.is_empty() || g.name.to_lowercase().contains(&f))
            .map(|(i, _)| i)
            .collect();
        let sort = if *shelf == Shelf::Recent {
            crate::config::SortOrder::LastPlayed
        } else {
            self.settings.sort
        };
        let games = &self.library.games;
        // The library is kept in name order, so a stable sort keeps names in order on ties.
        match sort {
            crate::config::SortOrder::Name => {}
            crate::config::SortOrder::LastPlayed => {
                v.sort_by_key(|&i| std::cmp::Reverse(games[i].last_played.unwrap_or(0)))
            }
            crate::config::SortOrder::Playtime => {
                v.sort_by_key(|&i| std::cmp::Reverse(games[i].playtime_secs))
            }
            crate::config::SortOrder::Added => {
                v.sort_by_key(|&i| std::cmp::Reverse(games[i].added))
            }
        }
        if *shelf == Shelf::Recent {
            v.truncate(RECENT_GAMES);
        }
        v
    }

    /// Shelves in display order: all games, each category, then uncategorized games (only
    /// when there are categories and some games have none).
    pub fn shelves(&self) -> Vec<Shelf> {
        let shown = || self.library.games.iter().filter(|g| !g.hidden);
        let mut v = vec![Shelf::All];
        if shown().any(|g| g.last_played.is_some()) {
            v.push(Shelf::Recent);
        }
        v.extend(self.library.categories.iter().cloned().map(Shelf::Cat));
        if !self.library.categories.is_empty() && shown().any(|g| g.categories.is_empty()) {
            v.push(Shelf::Uncategorized);
        }
        if self.library.games.iter().any(|g| g.hidden) {
            v.push(Shelf::Hidden);
        }
        v
    }

    pub fn shelf_collapsed(&self, shelf: &Shelf) -> bool {
        let k = shelf.key();
        self.settings
            .collapsed
            .iter()
            .any(|c| c.to_lowercase() == k)
    }

    /// The desktop side menu, top to bottom. "All games" lists every game only when there are
    /// no categories; otherwise it is a single row and the games are listed under their
    /// categories (a game with several categories appears under each).
    pub fn side_rows(&self) -> Vec<SideRow> {
        let mut rows = Vec::new();
        let has_cats = !self.library.categories.is_empty();
        for shelf in self.shelves() {
            let games = self.shelf_games(&shelf);
            // Hidden games stay out of the menu; the Hidden row shows them in the grid.
            let collapsible = !(has_cats && shelf == Shelf::All) && shelf != Shelf::Hidden;
            rows.push(SideRow::Header {
                shelf: shelf.clone(),
                count: games.len(),
                collapsible,
            });
            if collapsible && !self.shelf_collapsed(&shelf) {
                rows.extend(games.into_iter().map(|index| SideRow::Game {
                    shelf: shelf.clone(),
                    index,
                }));
            }
        }
        rows
    }

    /// Desktop mode with the side menu shown.
    pub fn sidebar_shown(&self) -> bool {
        !self.tenfoot() && self.settings.sidebar
    }

    /// Show another shelf in the grid, keeping the selected game if it is on it.
    pub fn set_shelf(&mut self, shelf: Shelf) {
        if self.shelf == shelf {
            return;
        }
        let keep = self.selected_game().map(|g| g.id.clone());
        self.shelf = shelf;
        self.sel = 0;
        if let Some(id) = keep {
            self.select_game_id(&id);
        }
    }

    /// Falls back to "All games" when the shown category no longer exists; clamps selections.
    pub fn fix_shelf(&mut self) {
        if !self.shelves().contains(&self.shelf) {
            self.shelf = Shelf::All;
        }
        let len = self.visible().len();
        if self.sel >= len {
            self.sel = len.saturating_sub(1);
        }
        let n = self.side_rows().len();
        if self.side_sel >= n {
            self.side_sel = n.saturating_sub(1);
        }
    }

    /// Next/previous shelf (LB/RB, [ ]): the 10-foot tabs, or the side menu's sections.
    fn cycle_shelf(&mut self, fwd: bool) {
        let shelves = self.shelves();
        let n = shelves.len();
        if n < 2 {
            return;
        }
        let i = shelves.iter().position(|s| *s == self.shelf).unwrap_or(0);
        let next = shelves[if fwd { (i + 1) % n } else { (i + n - 1) % n }].clone();
        self.set_shelf(next.clone());
        self.side_to_shelf(&next);
    }

    /// Moves the side menu's highlight to a shelf's header.
    fn side_to_shelf(&mut self, shelf: &Shelf) {
        if let Some(i) = self
            .side_rows()
            .iter()
            .position(|r| matches!(r, SideRow::Header { shelf: s, .. } if s == shelf))
        {
            self.side_sel = i;
        }
    }

    /// Collapses or opens a side-menu section (remembered across restarts).
    pub fn toggle_collapsed(&mut self, shelf: &Shelf) {
        let k = shelf.key();
        if self.shelf_collapsed(shelf) {
            self.settings.collapsed.retain(|c| c.to_lowercase() != k);
        } else {
            self.settings.collapsed.push(k);
        }
        self.save_settings();
        self.side_to_shelf(shelf);
    }

    /// Shows or hides the desktop side menu.
    pub fn toggle_sidebar(&mut self) {
        self.settings.sidebar = !self.settings.sidebar;
        self.side_focus = false;
        self.save_settings();
        self.toast(
            if self.settings.sidebar {
                "Side menu shown"
            } else {
                "Side menu hidden (F3 brings it back)"
            },
            false,
        );
    }

    pub fn selected_game(&self) -> Option<&Game> {
        self.visible()
            .get(self.sel)
            .map(|&i| &self.library.games[i])
    }

    pub fn detail_game(&self) -> Option<&Game> {
        self.library.get(&self.detail_id)
    }

    pub fn top_buttons(&self) -> Vec<Hit> {
        let mut v = vec![Hit::TopSearch, Hit::TopAdd];
        if self.settings.proton_downloads {
            v.push(Hit::TopProton);
        }
        v.push(Hit::TopSaves);
        v.push(Hit::TopOptions);
        v
    }

    /// The game page's buttons: Play, the game's launch options, then the smaller ones.
    pub fn detail_buttons(&self) -> Vec<Hit> {
        let mut v = vec![Hit::Play];
        if let Some(g) = self.detail_game() {
            v.extend((0..g.launch_options.len()).map(Hit::LaunchOpt));
        }
        v.extend([
            Hit::GameOpts,
            Hit::Mods,
            Hit::Saves,
            Hit::Profile,
            Hit::ViewLog,
        ]);
        if self.settings.steamgriddb {
            v.push(Hit::Cover);
        }
        v.push(Hit::Uninstall);
        v
    }

    fn focus_detail(&mut self, h: Hit) {
        self.detail_sel = self
            .detail_buttons()
            .iter()
            .position(|b| *b == h)
            .unwrap_or(0);
    }

    pub fn option_rows(&self) -> Vec<OptRow> {
        let mut v = vec![
            OptRow::UiMode,
            OptRow::Display,
            OptRow::Sort,
            OptRow::Sidebar,
            OptRow::Categories,
            OptRow::Theme,
            OptRow::Themes,
            OptRow::Images,
            OptRow::ProtonDl,
            OptRow::Sgdb,
        ];
        if self.settings.steamgriddb {
            v.extend([OptRow::SgdbKey, OptRow::SgdbAuto, OptRow::SgdbFetch]);
        }
        v.extend([
            OptRow::Updates,
            OptRow::Controller,
            OptRow::Controls,
            OptRow::IngameMenu,
            OptRow::TenfootGamescope,
            OptRow::Runners,
            OptRow::DefaultRunner,
            OptRow::Rescan,
            OptRow::Close,
        ]);
        v
    }

    /// "GE-Proton9-20 (Proton)", or for a Linux program how it starts ("Flatpak (…)").
    pub fn runner_text(&self, g: &Game) -> String {
        match g.runner_kind {
            RunnerKind::Native => crate::native::describe(&g.exe, &g.args),
            k => format!("{} ({})", self.runner_name(&g.runner), k.label()),
        }
    }

    pub fn runner_name(&self, path: &Path) -> String {
        self.runners
            .iter()
            .find(|r| r.path == path)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "none".into())
            })
    }

    pub fn toast(&mut self, msg: impl Into<String>, error: bool) {
        self.toast = Some((msg.into(), Instant::now(), error));
    }

    pub(crate) fn error(&mut self, title: &str, text: impl Into<String>) {
        self.message_scroll = 0;
        self.modal = Some(Modal::Message {
            title: title.into(),
            text: text.into(),
            error: true,
        });
    }

    pub(crate) fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.paths) {
            self.toast(format!("Could not save settings: {}", e), true);
        }
    }

    pub(crate) fn save_library(&mut self) {
        self.library.sort();
        if self.library_read_only {
            return self.toast(
                "Not saved: the library is read-only this session (see the message at start)",
                true,
            );
        }
        if !self.library_backed_up {
            self.library_backed_up = true;
            if let Err(e) = Library::backup(&self.paths) {
                self.toast(format!("Could not back up the library: {}", e), true);
            }
        }
        if let Err(e) = self.library.save(&self.paths) {
            self.toast(format!("Could not save library: {}", e), true);
        }
        self.library_mtime = library_mtime(&self.paths);
    }

    /// Picks up changes another play_killer made to the library file (`play_killer run`
    /// adding playtime while this one is open), checked every couple of seconds.
    fn reload_library_if_changed(&mut self) {
        if self.library_checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.library_checked = Instant::now();
        let m = library_mtime(&self.paths);
        if m.is_none() || m == self.library_mtime {
            return;
        }
        let text = match fs::read_to_string(self.paths.library_file()) {
            Ok(t) => t,
            Err(_) => return,
        };
        // A half-written or newer file is left alone; ours is saved over it only on a change.
        let Ok(lib) = Library::parse(&text) else {
            return;
        };
        if lib.version > library::LIBRARY_VERSION {
            return;
        }
        self.library_mtime = m;
        let sel = self.selected_game().map(|g| g.id.clone());
        self.library = lib;
        if let Some(id) = sel {
            self.select_game_id(&id);
        }
    }

    pub(crate) fn spawn<F>(&self, f: F)
    where
        F: FnOnce() -> AppEvent + Send + 'static,
    {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(f());
        });
    }

    /// Looks for a newer play_killer when the update check is on and a day has passed since
    /// the last look (`manual`: now, and say what was found).
    pub fn check_updates(&mut self, manual: bool) {
        if !self.settings.update_check {
            return;
        }
        let due = library::now().saturating_sub(self.settings.update_checked)
            >= crate::update::INTERVAL_SECS;
        if !manual && !due {
            return;
        }
        self.spawn(move || AppEvent::UpdateChecked {
            result: crate::update::check().map_err(|e| e.to_string()),
            manual,
        });
    }

    /// True when covers can be fetched: SteamGridDB on and a key entered.
    fn sgdb_ready(&self) -> bool {
        self.settings.steamgriddb && !self.settings.steamgriddb_key.trim().is_empty()
    }

    /// Fetches covers for newly added games that have none, if automatic covers are on.
    fn auto_covers(&mut self, ids: Vec<String>) {
        if self.settings.auto_covers && self.sgdb_ready() {
            self.queue_covers(ids);
        }
    }

    /// Adds games to the cover queue (skipping ones with a cover or already queued) and starts it.
    fn queue_covers(&mut self, ids: Vec<String>) -> usize {
        let mut n = 0;
        for id in ids {
            let has = self
                .library
                .get(&id)
                .map(|g| g.cover.is_some())
                .unwrap_or(true);
            if !has && !self.cover_queue.contains(&id) {
                self.cover_queue.push_back(id);
                n += 1;
            }
        }
        self.next_cover();
        n
    }

    /// Looks up the next queued game's cover in the background.
    fn next_cover(&mut self) {
        if self.cover_busy || !self.sgdb_ready() {
            return;
        }
        while let Some(id) = self.cover_queue.pop_front() {
            let Some(g) = self.library.get(&id).filter(|g| g.cover.is_none()) else {
                if let Some(r) = self.cover_run.as_mut() {
                    r.1 += 1;
                }
                continue;
            };
            let name = g.name.clone();
            let key = self.settings.steamgriddb_key.clone();
            let dir = self.paths.covers();
            self.cover_busy = true;
            self.spawn(move || {
                let _ = fs::create_dir_all(&dir);
                AppEvent::AutoCover {
                    result: sgdb::auto_cover(&key, &name, &dir, &id).map_err(|e| e.to_string()),
                    game_id: id,
                }
            });
            return;
        }
        self.finish_cover_run();
    }

    fn finish_cover_run(&mut self) {
        if let Some((found, _, total)) = self.cover_run.take() {
            self.toast(
                format!(
                    "Found covers for {} of {} game{}",
                    found,
                    total,
                    if total == 1 { "" } else { "s" }
                ),
                false,
            );
        }
    }

    /// Options › Fetch missing covers: every game without a cover.
    fn fetch_missing_covers(&mut self) {
        if !self.sgdb_ready() {
            return self.toast(
                "Add your SteamGridDB API key (steamgriddb.com → Preferences → API)",
                false,
            );
        }
        if self.cover_run.is_some() {
            return self.toast("Already fetching covers", false);
        }
        let ids: Vec<String> = self
            .library
            .games
            .iter()
            .filter(|g| g.cover.is_none())
            .map(|g| g.id.clone())
            .collect();
        if ids.is_empty() {
            return self.toast("Every game has a cover", false);
        }
        let queued_before = self.cover_queue.len() + usize::from(self.cover_busy);
        let n = self.queue_covers(ids);
        self.cover_run = Some((0, 0, n + queued_before));
        self.toast(
            format!("Looking for covers for {} games…", n + queued_before),
            false,
        );
    }

    fn select_game_id(&mut self, id: &str) {
        let vis = self.visible();
        if let Some(pos) = vis.iter().position(|&i| self.library.games[i].id == id) {
            self.sel = pos;
        }
    }

    pub fn rescan_runners(&mut self) {
        self.runners = runners::detect(&self.paths);
        self.installed = downloads::load_installed(&self.paths);
    }

    /// True when keystrokes should be treated as text rather than hotkeys.
    pub fn wants_text(&self) -> bool {
        match &self.modal {
            Some(Modal::TextEdit { .. })
            | Some(Modal::FilePicker(_))
            | Some(Modal::OutPick { .. }) => true,
            Some(_) => false,
            None => match self.screen {
                Screen::Form => Form::is_text(self.form.focus),
                Screen::Library => self.searching,
                _ => false,
            },
        }
    }

    // ------------------------------------------------------------ dispatch

    pub fn dispatch(&mut self, a: Action) {
        if matches!(a, Action::Char(_) | Action::Backspace | Action::ClearLine) {
            // Typing on a keyboard: the on-screen one isn't needed.
            self.osk = None;
        }
        match a {
            Action::ToggleUi => {
                self.ui_mode = self.ui_mode.toggle();
                self.side_focus = false;
                self.toast(format!("{} UI", self.ui_mode.label()), false);
                return;
            }
            Action::Sidebar if self.modal.is_none() => {
                if self.tenfoot() {
                    self.toast("The side menu is part of the desktop UI", false);
                } else {
                    self.toggle_sidebar();
                }
                return;
            }
            Action::Click(x, y) => {
                if self.capture.take().is_some() {
                    self.toast("Binding cancelled", false);
                    return;
                }
                return self.click(x, y);
            }
            Action::RightClick(x, y) => return self.right_click(x, y),
            Action::ScrollUp(..) => return self.dispatch(Action::Up),
            Action::ScrollDown(..) => return self.dispatch(Action::Down),
            _ => {}
        }
        if let Some(m) = self.modal.take() {
            let keep = self.modal_action(m, a);
            if self.modal.is_none() {
                self.modal = keep;
            }
            return;
        }
        match self.screen {
            Screen::Library => self.library_action(a),
            Screen::Details => self.details_action(a),
            Screen::Form => self.form_action(a),
            Screen::Proton => self.proton_action(a),
            Screen::Covers => self.covers_action(a),
            Screen::Controls => self.controls_action(a),
            Screen::GameOpts | Screen::Mods | Screen::Saves | Screen::GameSaves => {
                self.page_action(a)
            }
            Screen::Themes => self.themes_action(a),
        }
    }

    fn click(&mut self, x: u16, y: u16) {
        let start = if self.modal.is_some() {
            self.modal_hits_from.min(self.hits.len())
        } else {
            0
        };
        let hit = self.hits[start..]
            .iter()
            .rev()
            .find(|(r, _)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
            .map(|(_, h)| *h);
        match (hit, self.modal.take()) {
            (None, Some(Modal::Options)) => {}
            (None, Some(m)) => self.modal = Some(m),
            (Some(h), Some(m)) => {
                let keep = self.modal_click(m, h);
                if self.modal.is_none() {
                    self.modal = keep;
                }
            }
            (Some(h), None) => self.activate(h, true),
            (None, None) => {}
        }
    }

    /// Run whatever a button / tile does. `mouse` means it came from a click.
    fn activate(&mut self, h: Hit, mouse: bool) {
        match h {
            Hit::Tile(i) => {
                self.top_focus = None;
                if mouse && self.sel != i && !self.tenfoot() {
                    self.sel = i;
                } else {
                    self.sel = i;
                    self.open_details();
                }
            }
            Hit::TopAdd => self.open_form(None),
            Hit::TopProton => self.open_proton(),
            Hit::TopSaves => self.open_saves(),
            Hit::TopOptions => self.modal = Some(Modal::Options),
            Hit::TopSearch => {
                self.screen = Screen::Library;
                self.searching = true;
                self.top_focus = None;
            }
            Hit::Back => self.go_back(),
            Hit::Play => {
                self.detail_sel = 0;
                let id = self.detail_id.clone();
                if self.running.contains_key(&id) {
                    self.stop_run(&id);
                } else {
                    self.launch(&id);
                }
            }
            Hit::Uninstall => {
                self.detail_sel = self
                    .detail_buttons()
                    .iter()
                    .position(|h| *h == Hit::Uninstall)
                    .unwrap_or(0);
                let id = self.detail_id.clone();
                self.confirm_uninstall(&id);
            }
            Hit::Cover => {
                self.detail_sel = self
                    .detail_buttons()
                    .iter()
                    .position(|h| *h == Hit::Cover)
                    .unwrap_or(0);
                let id = self.detail_id.clone();
                self.open_covers(&id);
            }
            Hit::Profile => {
                self.detail_sel = self
                    .detail_buttons()
                    .iter()
                    .position(|h| *h == Hit::Profile)
                    .unwrap_or(0);
                let id = self.detail_id.clone();
                self.open_ingame(Some(id));
            }
            Hit::ViewLog => {
                self.detail_sel = self
                    .detail_buttons()
                    .iter()
                    .position(|h| *h == Hit::ViewLog)
                    .unwrap_or(0);
                let id = self.detail_id.clone();
                self.show_log(&id);
            }
            Hit::GameOpts => {
                self.focus_detail(h);
                self.open_page(Screen::GameOpts);
            }
            Hit::Mods => {
                self.focus_detail(h);
                self.open_page(Screen::Mods);
            }
            Hit::Saves => {
                self.focus_detail(h);
                self.saves_return = Screen::Details;
                self.open_page(Screen::GameSaves);
            }
            Hit::LaunchOpt(i) => {
                self.focus_detail(h);
                let id = self.detail_id.clone();
                self.launch_run(&id, Run::Option(i));
            }
            Hit::PageRow(i) => self.page_click(i),
            Hit::ThemeRow(i) => self.theme_click(i),
            Hit::CtlTab(i) => self.set_ctl_tab(i),
            Hit::IgBar(i) => {
                self.ig_focus = IgFocus::Bar(i);
                self.ingame_action(Action::Select);
            }
            Hit::IgSection(i) => {
                self.ig_section = i;
                self.ig_focus = IgFocus::Sections(i);
            }
            Hit::IgCell(r, c) => {
                self.ig_focus = IgFocus::Row(r, c);
                self.ingame_action(Action::Select);
            }
            Hit::FormRow(i) => {
                if self.form.focus == i || !Form::is_text(i) {
                    self.form.focus = i;
                    self.form_activate();
                } else {
                    self.form.focus = i;
                }
            }
            Hit::ListRow(i) => match self.screen {
                Screen::Proton => {
                    if self.proton.sel == i {
                        if self.proton.tab == INSTALLED_TAB {
                            self.confirm_delete_runner();
                        } else {
                            self.proton_download();
                        }
                    }
                    self.proton.sel = i;
                }
                Screen::Covers => {
                    let already = self.covers.as_ref().map(|c| match c.stage {
                        CoverStage::Games => c.game_sel == i,
                        CoverStage::Images => c.sel == i,
                    });
                    if let Some(c) = self.covers.as_mut() {
                        match c.stage {
                            CoverStage::Games => c.game_sel = i,
                            CoverStage::Images => c.sel = i,
                        }
                    }
                    if already == Some(true) {
                        self.covers_action(Action::Select);
                    }
                }
                _ => {}
            },
            Hit::Tab(i) => match self.screen {
                Screen::Proton => {
                    let tabs = self.proton_tabs();
                    let t = tabs.get(i).copied().unwrap_or(INSTALLED_TAB);
                    self.set_proton_tab(t);
                }
                Screen::Covers => {
                    let kind = if i == 0 {
                        ImageKind::Cover
                    } else {
                        ImageKind::Icon
                    };
                    self.set_cover_kind(kind);
                }
                _ => {}
            },
            Hit::CtlBar(i) => {
                self.ctl_focus = CtlFocus::Bar(i);
                self.controls_action(Action::Select);
            }
            Hit::CtlCell(r, c) => {
                self.ctl_focus = CtlFocus::Table(r, c);
                self.start_capture(r, c);
            }
            Hit::CtlTune(i) => {
                self.ctl_focus = CtlFocus::Tune(i);
                self.adjust_tuning(i, true);
            }
            Hit::SideRow(i) => {
                self.screen = Screen::Library;
                self.top_focus = None;
                self.side_focus = true;
                let again = self.side_sel == i;
                self.side_sel = i;
                match self.side_rows().get(i).cloned() {
                    Some(SideRow::Header {
                        shelf, collapsible, ..
                    }) => {
                        self.set_shelf(shelf.clone());
                        // clicking a header opens/closes its section
                        if collapsible && (mouse || again) {
                            self.toggle_collapsed(&shelf);
                        }
                    }
                    Some(SideRow::Game { shelf, index }) => {
                        self.set_shelf(shelf);
                        let id = self.library.games[index].id.clone();
                        self.select_game_id(&id);
                        if again {
                            self.open_details();
                        }
                    }
                    None => {}
                }
            }
            Hit::SideToggle => self.toggle_sidebar(),
            Hit::ShelfTab(i) => {
                if let Some(s) = self.shelves().get(i).cloned() {
                    self.top_focus = None;
                    self.set_shelf(s);
                }
            }
            Hit::OptionRow(_) | Hit::ModalButton(_) => {}
        }
    }

    /// Follows the side menu's highlight: show its section in the grid and select its game.
    fn side_follow(&mut self) {
        match self.side_rows().get(self.side_sel).cloned() {
            Some(SideRow::Header { shelf, .. }) => self.set_shelf(shelf),
            Some(SideRow::Game { shelf, index }) => {
                self.set_shelf(shelf);
                let id = self.library.games[index].id.clone();
                self.select_game_id(&id);
            }
            None => {}
        }
    }

    /// Keyboard/controller input while the side menu has focus.
    fn side_action(&mut self, a: Action) {
        let rows = self.side_rows();
        let n = rows.len();
        if n == 0 {
            self.side_focus = false;
            return self.library_action(a);
        }
        self.side_sel = self.side_sel.min(n - 1);
        let row = rows[self.side_sel].clone();
        match a {
            Action::Up => {
                if self.side_sel == 0 {
                    self.top_focus = Some(self.top_buttons().len() - 1);
                    self.side_focus = false;
                    return;
                }
                self.side_sel -= 1;
                self.side_follow();
            }
            Action::Down => {
                if self.side_sel + 1 < n {
                    self.side_sel += 1;
                    self.side_follow();
                }
            }
            Action::PageUp => {
                self.side_sel = self.side_sel.saturating_sub(10);
                self.side_follow();
            }
            Action::PageDown => {
                self.side_sel = (self.side_sel + 10).min(n - 1);
                self.side_follow();
            }
            Action::Home => {
                self.side_sel = 0;
                self.side_follow();
            }
            Action::End => {
                self.side_sel = n - 1;
                self.side_follow();
            }
            Action::Right | Action::Tab | Action::Back => self.side_focus = false,
            Action::Left => match row {
                SideRow::Game { shelf, .. } => self.side_to_shelf(&shelf),
                SideRow::Header {
                    shelf,
                    collapsible: true,
                    ..
                } if !self.shelf_collapsed(&shelf) => self.toggle_collapsed(&shelf),
                _ => {}
            },
            Action::Select => match row {
                SideRow::Header {
                    shelf,
                    collapsible: true,
                    ..
                } => {
                    self.set_shelf(shelf.clone());
                    self.toggle_collapsed(&shelf);
                }
                SideRow::Header { shelf, .. } => {
                    self.set_shelf(shelf);
                    self.side_focus = false;
                }
                SideRow::Game { .. } => {
                    self.side_follow();
                    self.open_details();
                }
            },
            _ => self.library_global(a),
        }
    }

    /// Puts the side menu's highlight on the grid's selected game (or its section header).
    fn side_from_grid(&mut self) {
        let rows = self.side_rows();
        let sel = self.selected_game().map(|g| g.id.clone());
        let at = rows
            .iter()
            .position(|r| match (r, &sel) {
                (SideRow::Game { shelf, index }, Some(id)) => {
                    *shelf == self.shelf && self.library.games[*index].id == *id
                }
                _ => false,
            })
            .or_else(|| {
                rows.iter().position(
                    |r| matches!(r, SideRow::Header { shelf, .. } if *shelf == self.shelf),
                )
            });
        if let Some(i) = at {
            self.side_sel = i;
        }
    }

    fn go_back(&mut self) {
        match self.screen {
            Screen::Library => {}
            Screen::Details | Screen::Proton => self.screen = Screen::Library,
            Screen::GameOpts | Screen::Mods | Screen::Saves | Screen::GameSaves => {
                self.page_action(Action::Back)
            }
            Screen::Themes => self.themes_action(Action::Back),
            Screen::Controls => {
                self.capture = None;
                self.screen = self.ctl_return;
                self.modal = Some(Modal::Options);
            }
            Screen::Form => {
                self.screen = if self.form.editing.is_some() {
                    Screen::Details
                } else {
                    Screen::Library
                }
            }
            Screen::Covers => {
                let back_to_games = self
                    .covers
                    .as_ref()
                    .map(|c| c.stage == CoverStage::Images && c.games.len() > 1)
                    .unwrap_or(false);
                if back_to_games {
                    if let Some(c) = self.covers.as_mut() {
                        c.stage = CoverStage::Games;
                        c.error = None;
                    }
                } else {
                    self.covers = None;
                    self.screen = Screen::Details;
                }
            }
        }
    }

    // ------------------------------------------------------------ library

    fn library_action(&mut self, a: Action) {
        let len = self.visible().len();
        if self.searching {
            match a {
                Action::Char(c) => {
                    self.filter.push(c);
                    self.sel = 0;
                }
                Action::Backspace => {
                    self.filter.pop();
                    self.sel = 0;
                }
                Action::ClearLine => self.filter.clear(),
                Action::Select | Action::Down | Action::Tab => self.searching = false,
                Action::Back => {
                    self.searching = false;
                    self.filter.clear();
                }
                _ => {}
            }
            return;
        }
        if let Some(tf) = self.top_focus {
            let btns = self.top_buttons();
            let tf = tf.min(btns.len() - 1);
            match a {
                Action::Left | Action::BackTab => self.top_focus = Some(tf.saturating_sub(1)),
                Action::Right | Action::Tab => self.top_focus = Some((tf + 1).min(btns.len() - 1)),
                Action::Down | Action::Back => {
                    self.top_focus = None;
                    // the leftmost buttons drop into the side menu, the rest into the grid
                    if self.sidebar_shown() && tf == 0 && a == Action::Down {
                        self.side_focus = true;
                        self.side_from_grid();
                    }
                }
                Action::Select => self.activate(btns[tf], false),
                Action::Up => {}
                _ => self.library_global(a),
            }
            return;
        }
        if self.side_focus && self.sidebar_shown() {
            return self.side_action(a);
        }
        let cols = self.grid_cols.max(1);
        let page = cols * self.grid_rows_vis.max(1);
        match a {
            Action::Left if self.sidebar_shown() && (len == 0 || self.sel.is_multiple_of(cols)) => {
                self.side_focus = true;
                self.side_from_grid();
            }
            Action::Up => {
                if self.sel < cols {
                    self.top_focus = Some(self.top_buttons().len() - 1);
                } else {
                    self.sel -= cols;
                }
            }
            Action::Down => {
                if self.sel + cols < len {
                    self.sel += cols;
                } else if len > 0 && self.sel / cols < (len - 1) / cols {
                    self.sel = len - 1;
                }
            }
            Action::Left => self.sel = self.sel.saturating_sub(1),
            Action::Right | Action::Tab => {
                if self.sel + 1 < len {
                    self.sel += 1
                }
            }
            Action::BackTab => self.sel = self.sel.saturating_sub(1),
            Action::PageUp => self.sel = self.sel.saturating_sub(page),
            Action::PageDown => self.sel = (self.sel + page).min(len.saturating_sub(1)),
            Action::Home => self.sel = 0,
            Action::End => self.sel = len.saturating_sub(1),
            Action::Select => {
                if len == 0 {
                    self.open_form(None);
                } else {
                    self.open_details();
                }
            }
            Action::Back => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                }
            }
            _ => self.library_global(a),
        }
    }

    /// Hotkeys available from the library regardless of focus.
    fn library_global(&mut self, a: Action) {
        match a {
            Action::Options => self.modal = Some(Modal::Options),
            Action::Proton => self.open_proton(),
            Action::Add => self.open_form(None),
            Action::Search => {
                self.top_focus = None;
                self.searching = true;
            }
            Action::Quit => self.quit = true,
            Action::NextTab => self.cycle_shelf(true),
            Action::PrevTab => self.cycle_shelf(false),
            Action::Play => {
                if let Some(id) = self.selected_game().map(|g| g.id.clone()) {
                    self.launch(&id);
                }
            }
            Action::Refresh => {
                self.rescan_runners();
                self.toast(format!("Found {} runners", self.runners.len()), false);
            }
            Action::Edit => {
                if let Some(id) = self.selected_game().map(|g| g.id.clone()) {
                    self.open_form(Some(&id));
                }
            }
            Action::Delete => {
                if let Some(id) = self.selected_game().map(|g| g.id.clone()) {
                    self.confirm_uninstall(&id);
                }
            }
            Action::Cover => {
                if let Some(id) = self.selected_game().map(|g| g.id.clone()) {
                    self.detail_id = id.clone();
                    self.open_covers(&id);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn open_details(&mut self) {
        if let Some(id) = self.selected_game().map(|g| g.id.clone()) {
            self.detail_id = id;
            self.detail_sel = 0;
            self.screen = Screen::Details;
        }
    }

    // ------------------------------------------------------------ details

    fn details_action(&mut self, a: Action) {
        let btns = self.detail_buttons();
        let last = btns.len() - 1;
        // Play is on its own row; the other buttons sit in `detail_cols` columns below it.
        let cols = self.detail_cols.max(1);
        let sel = self.detail_sel.min(last);
        match a {
            Action::Left | Action::BackTab => self.detail_sel = sel.saturating_sub(1),
            Action::Right | Action::Tab => self.detail_sel = (sel + 1).min(last),
            Action::Up => {
                self.detail_sel = sel.saturating_sub(cols);
            }
            Action::Down => {
                self.detail_sel = if sel == 0 {
                    1.min(last)
                } else {
                    (sel + cols).min(last)
                };
            }
            Action::Select => {
                let h = btns[self.detail_sel.min(btns.len() - 1)];
                self.activate(h, false);
            }
            Action::Back | Action::Quit => self.screen = Screen::Library,
            Action::Play => {
                let id = self.detail_id.clone();
                self.launch(&id);
            }
            Action::Edit => {
                let id = self.detail_id.clone();
                self.open_form(Some(&id));
            }
            Action::Delete => {
                let id = self.detail_id.clone();
                self.confirm_uninstall(&id);
            }
            Action::Cover => {
                if self.settings.steamgriddb {
                    let id = self.detail_id.clone();
                    self.open_covers(&id);
                }
            }
            Action::Options => self.modal = Some(Modal::Options),
            Action::Proton => self.open_proton(),
            Action::PrevTab => self.open_page(Screen::GameOpts),
            Action::NextTab => self.open_page(Screen::Mods),
            _ => {}
        }
    }

    fn confirm_uninstall(&mut self, id: &str) {
        let Some(g) = self.library.get(id) else {
            return;
        };
        let root = self.paths.prefixes();
        let can = g.prefix.starts_with(&root) && g.prefix != root && g.prefix.exists();
        self.modal = Some(Modal::Confirm {
            kind: ConfirmKind::Uninstall {
                id: id.into(),
                can_delete_prefix: can,
            },
            sel: 0,
        });
    }

    fn uninstall(&mut self, id: &str, delete_prefix: bool) {
        let Some(pos) = self.library.games.iter().position(|g| g.id == id) else {
            return;
        };
        let g = self.library.games.remove(pos);
        crate::shortcuts::remove_desktop(&g);
        for p in [&g.cover, &g.icon].into_iter().flatten() {
            if p.starts_with(self.paths.covers()) || p.starts_with(self.paths.icons()) {
                let _ = fs::remove_file(p);
            }
        }
        let mut msg = format!("Removed {}", g.name);
        if delete_prefix {
            let root = self.paths.prefixes();
            if g.prefix.starts_with(&root) && g.prefix != root {
                match fs::remove_dir_all(&g.prefix) {
                    Ok(_) => msg.push_str(" and deleted its prefix"),
                    Err(e) => {
                        msg = format!("Removed {}, but deleting the prefix failed: {}", g.name, e)
                    }
                }
            }
        }
        self.save_library();
        self.screen = Screen::Library;
        self.sel = self.sel.min(self.visible().len().saturating_sub(1));
        self.toast(msg, false);
    }

    // ------------------------------------------------------------ launching

    pub fn launch(&mut self, id: &str) {
        self.launch_run(id, Run::Game)
    }

    /// Starts the game, one of its launch options, or a tool in its prefix.
    pub fn launch_run(&mut self, id: &str, run: Run) {
        let Some(g) = self.library.get(id).cloned() else {
            return;
        };
        let (exe, args, tool) = match &run {
            Run::Game => (g.exe.clone(), g.args.clone(), None),
            Run::Option(i) => match g.launch_options.get(*i) {
                Some(o) => (o.exe.clone(), o.args.clone(), None),
                None => return,
            },
            Run::Tool { exe, args, label } => (exe.clone(), args.clone(), Some(label.clone())),
        };
        if self.running.contains_key(id) {
            let msg = match &tool {
                Some(l) => format!(
                    "{} is running — stop it before starting {} in its prefix",
                    g.name, l
                ),
                None => format!("{} is already running", g.name),
            };
            self.toast(msg, false);
            return;
        }
        if self.installing_id.as_deref() == Some(id) {
            return self.toast("Its installer is still running", false);
        }
        self.ensure_ia32();
        // Tools start directly in the prefix (like installers) and log separately.
        let prepared = match self.prepare_run_as(
            &g,
            &exe,
            &args,
            tool.is_some(),
            tool.as_ref().map(|_| "tools"),
        ) {
            Ok(p) => p,
            Err(problems) => {
                return self.error(
                    &match &tool {
                        Some(l) => format!("Can't start {}", l),
                        None => format!("Can't launch {}", g.name),
                    },
                    format!(
                        "play_killer checked the setup before starting and found:\n\n{}",
                        diagnose::describe(&problems)
                    ),
                )
            }
        };
        let program = PathBuf::from(prepared.cmd.get_program());
        let overlay = prepared.overlay.clone();
        let menu = overlay.is_some();
        let mut cmd = prepared.cmd;
        let init = prepared.init;
        let ws = prepared.ws.clone();
        let log_path = prepared.log.clone();
        let prefix = g.prefix.clone();
        let ia32 = self.ia32.flatten();
        let needs32 = diagnose::needs_32bit_host(g.runner_kind, &g.runner);
        self.run_info.insert(
            g.id.clone(),
            RunInfo {
                log: prepared.log,
                warnings: prepared.warnings,
                kind: g.runner_kind,
                prefix: g.prefix.clone(),
                ws: prepared.ws,
                direct: prepared.direct,
                run: run.clone(),
            },
        );

        // In-game remapping: a helper process owns the controller while the game runs.
        let profile = mapper::effective(&self.paths, &g.id);
        let supported = cfg!(all(target_os = "linux", feature = "controller"));
        let mut remap =
            self.settings.ingame_remap && profile.enabled && supported && tool.is_none();
        if remap && self.mapper_game.is_some() {
            self.toast(
                "Another remapped game is running — launching this one without remapping",
                false,
            );
            remap = false;
        }
        let (vid, pid) = virtual_ids(&self.pad_status.ids);
        let mut mapper_cmd = None;
        if remap {
            let pf = self.paths.cache.join(format!("mapper-{}.json", g.id));
            let log = fs::File::create(self.paths.logs().join("mapper.log"));
            // PLAY_KILLER_MAPPER_EXE lets tests (or packagers) substitute the helper binary.
            let exe = std::env::var_os("PLAY_KILLER_MAPPER_EXE")
                .map(PathBuf::from)
                .map(Ok)
                .unwrap_or_else(std::env::current_exe);
            match (serde_json::to_string(&profile), exe, log) {
                (Ok(json), Ok(exe), Ok(log)) if fs::write(&pf, &json).is_ok() => {
                    let mut c = std::process::Command::new(exe);
                    c.arg("--mapper")
                        .arg(&pf)
                        .arg(format!("{:04x}", vid))
                        .arg(format!("{:04x}", pid));
                    // The in-game menu gets the Guide button from the mapper, which owns the pad.
                    if menu {
                        c.env("PLAY_KILLER_INGAME_MENU", "1").stdin(Stdio::piped());
                    } else {
                        c.stdin(Stdio::null());
                    }
                    c.stdout(Stdio::piped()).stderr(log);
                    mapper_cmd = Some(c);
                    self.controller_suspended = true;
                    self.mapper_game = Some(g.id.clone());
                }
                _ => self.toast("Could not prepare controller remapping", true),
            }
        }
        // Plain Wine reads Sony/Valve pads through hidraw unless told not to (done once per prefix).
        let marker = g.prefix.join(".play_killer_winebus");
        let wine_reg = (mapper_cmd.is_some()
            && g.runner_kind == RunnerKind::Wine
            && !marker.exists())
        .then(|| {
            let mut c = runners::wine_command(&g.runner);
            c.env("WINEPREFIX", &g.prefix)
                .args([
                    "reg",
                    "add",
                    r"HKLM\System\CurrentControlSet\Services\winebus",
                    "/v",
                    "DisableHidraw",
                    "/t",
                    "REG_DWORD",
                    "/d",
                    "1",
                    "/f",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            c
        });
        let virtual_pad = profile.virtual_pad;
        let kind = g.runner_kind;
        // Wine/Proton games: note the prefix's user folders, to find where the game saves.
        let save_roots = if tool.is_none() {
            crate::saves::user_roots(&g)
        } else {
            Vec::new()
        };

        self.running.insert(g.id.clone(), Instant::now());
        if let Some(sock) = &overlay {
            self.listen_overlay(&g.id, sock);
        }
        if let Some(label) = tool {
            self.toast(format!("Starting {}…", label), false);
            self.tool_runs.insert(g.id.clone(), label);
        } else {
            if let Some(gm) = self.library.get_mut(id) {
                gm.last_played = Some(library::now());
            }
            self.save_library();
            self.toast(format!("Launching {}…", g.name), false);
        }
        let id = g.id.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut helper = None;
            if let Some(mut mc) = mapper_cmd {
                match start_mapper(&mut mc, menu.then(|| (id.clone(), tx.clone()))) {
                    Ok((mut child, msg)) => {
                        if let Some(stdin) = child.stdin.take() {
                            let _ = tx.send(AppEvent::MapperStdin(id.clone(), stdin));
                        }
                        let except = if virtual_pad {
                            format!("0x{:04x}/0x{:04x}", vid, pid)
                        } else {
                            "0x0000/0x0000".into()
                        };
                        // The game's SDL (native, Wine's winebus and Proton) only sees the virtual pad.
                        cmd.env("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT", except);
                        cmd.env("PROTON_DISABLE_HIDRAW", "1");
                        cmd.env("PROTON_ENABLE_HIDRAW", "0");
                        if let Some(mut r) = wine_reg {
                            if r.status().map(|s| s.success()).unwrap_or(false) {
                                let _ = fs::write(&marker, "DisableHidraw=1\n");
                            }
                        }
                        let _ = tx.send(AppEvent::MapperStatus {
                            game_id: id.clone(),
                            result: Ok(msg),
                        });
                        helper = Some(child);
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::MapperStatus {
                            game_id: id.clone(),
                            result: Err(e),
                        });
                    }
                }
            }
            let stop_helper = |helper: Option<std::process::Child>| {
                if let Some(mut h) = helper {
                    let _ = h.kill();
                    let _ = h.wait();
                }
            };
            if let Err(e) =
                run_prefix_init(init, &id, &tx, &ws, &log_path, kind, &prefix, ia32, needs32)
            {
                stop_helper(helper);
                let _ = tx.send(AppEvent::LaunchFailed {
                    game_id: id,
                    error: e,
                    installer: false,
                });
                return;
            }
            let before = crate::saves::snapshot(&save_roots);
            let started = Instant::now();
            match spawn_tracked(&mut cmd, &id, &tx) {
                Ok(mut child) => {
                    let code = child.wait().ok().and_then(|s| s.code());
                    stop_helper(helper);
                    if !save_roots.is_empty() {
                        let after = crate::saves::snapshot(&save_roots);
                        let dirs = crate::saves::found(&save_roots, &before, &after);
                        if !dirs.is_empty() {
                            let _ = tx.send(AppEvent::SavesFound {
                                game_id: id.clone(),
                                dirs,
                            });
                        }
                    }
                    let _ = tx.send(AppEvent::GameExited {
                        id,
                        secs: started.elapsed().as_secs(),
                        code,
                    });
                }
                Err(e) => {
                    stop_helper(helper);
                    let p = diagnose::explain_spawn(&e, &program, kind);
                    let _ = tx.send(AppEvent::LaunchFailed {
                        game_id: id,
                        error: diagnose::describe(&[p]),
                        installer: false,
                    });
                }
            }
        });
    }

    /// Check the setup and build (but don't start) the command that runs `exe` for game `g`.
    /// Output goes to the game's log, which starts with a header describing the launch.
    fn prepare_run(
        &self,
        g: &Game,
        exe: &Path,
        args: &str,
        installer: bool,
    ) -> Result<Prepared, Vec<diagnose::Problem>> {
        self.prepare_run_as(g, exe, args, installer, None)
    }

    /// `prepare_run`, writing to `<game>-<log_tag>.log` instead of the game's own log.
    pub(crate) fn prepare_run_as(
        &self,
        g: &Game,
        exe: &Path,
        args: &str,
        installer: bool,
        log_tag: Option<&str>,
    ) -> Result<Prepared, Vec<diagnose::Problem>> {
        let ia32 = self.ia32.flatten();
        let arch = self
            .runners
            .iter()
            .find(|r| r.path == g.runner)
            .and_then(|r| r.arch)
            .or_else(|| runners::detect_arch(g.runner_kind, &g.runner, &g.runner));
        let native = g.runner_kind == RunnerKind::Native;
        // An emulator's game file goes with the emulator (also in launch options using it).
        let rom = g.rom.as_deref().filter(|_| native && exe == g.exe);
        let problems = if native {
            let mut v = crate::native::preflight(exe, args);
            if let Some(r) = rom {
                v.extend(crate::native::rom_problems(exe, args, r));
            }
            v
        } else {
            diagnose::preflight(&diagnose::Check {
                kind: g.runner_kind,
                runner: &g.runner,
                exe,
                prefix: &g.prefix,
                ia32,
                arch,
            })
        };
        let mut problems = problems;
        let (tools, overlay) = self.launch_tools(g, installer);
        if !installer {
            let flatpak = native && crate::native::flatpak_id(exe, args).is_some();
            problems.extend(tools.problems(flatpak));
        }
        if problems
            .iter()
            .any(|p| p.severity == diagnose::Severity::Error)
        {
            return Err(problems);
        }
        let io_problem = |what: String, e: std::io::Error| {
            vec![diagnose::Problem {
                severity: diagnose::Severity::Error,
                what: format!("{}: {}", what, e),
                fix: "Check the permissions of play_killer's data folder (and that the disk isn't full or read-only).".into(),
            }]
        };
        if !native {
            fs::create_dir_all(&g.prefix).map_err(|e| {
                io_problem(
                    format!("Couldn't create the prefix {}", g.prefix.display()),
                    e,
                )
            })?;
        }
        let log_path = self.paths.logs().join(match log_tag {
            Some(t) => format!("{}-{}.log", library::slug(&g.name), t),
            None => format!("{}.log", library::slug(&g.name)),
        });
        let mut log = fs::File::create(&log_path).map_err(|e| {
            io_problem(format!("Couldn't create the log {}", log_path.display()), e)
        })?;
        // Proton: start installers, programs that ask for admin rights, and games that failed
        // through Proton's steam.exe helper before, directly with `runinprefix`.
        let (direct, why) = if g.runner_kind != RunnerKind::Proton {
            (false, "")
        } else if installer {
            (true, "installers don't need Proton's Steam helper, which can't start programs that ask for admin rights")
        } else {
            match g.proton_direct {
                Some(true) => (
                    true,
                    "this game failed through Proton's Steam helper before",
                ),
                Some(false) => (false, ""),
                None if runners::requests_admin(exe) => {
                    (true, "the program's manifest asks for administrator rights")
                }
                None => (false, ""),
            }
        };
        let argv = if native {
            crate::native::game_args(exe, args, rom)
        } else {
            library::split_args(args)
        };
        let mut cmd = runners::build_command(
            g.runner_kind,
            &g.runner,
            exe,
            &argv,
            &g.prefix,
            &self.paths,
            direct,
        );
        let mut env_notes = Vec::new();
        if direct {
            env_notes.push(format!(
                "starting the program directly (Proton runinprefix): {}",
                why
            ));
        }
        if !native && std::env::var_os("WINEDEBUG").is_none() {
            // Keep real errors in the log but drop Wine's flood of "fixme" lines.
            cmd.env("WINEDEBUG", "fixme-all");
        }
        let overrides = g.dll_override_string();
        if !native && !overrides.is_empty() {
            // The game's overrides first; any set in play_killer's own environment still apply.
            let v = match std::env::var("WINEDLLOVERRIDES") {
                Ok(old) if !old.is_empty() => format!("{};{}", overrides, old),
                _ => overrides,
            };
            env_notes.push(format!(
                "DLL overrides from the game's Proton options: {}",
                v
            ));
            cmd.env("WINEDLLOVERRIDES", v);
        }
        let game_env: Vec<&library::EnvVar> = g
            .env
            .iter()
            .filter(|e| library::env_key_ok(&e.key))
            .collect();
        if !game_env.is_empty() {
            env_notes.push(format!(
                "environment from the game's settings: {}",
                game_env
                    .iter()
                    .map(|e| format!("{}={}", e.key, e.value))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        let wants_wow64 = game_env.iter().any(|e| e.key == "PROTON_USE_WOW64");
        if g.runner_kind == RunnerKind::Proton
            && !wants_wow64
            && std::env::var_os("PROTON_USE_WOW64").is_none()
            && !diagnose::host_has_lib32()
            && diagnose::needs_32bit_host(g.runner_kind, &g.runner)
            && runners::proton_supports_wow64(&g.runner)
        {
            // Without the host's 32-bit libraries, 32-bit programs (most installers) can't start
            // in Proton's default mode; WoW64 mode runs them through the 64-bit side instead.
            cmd.env("PROTON_USE_WOW64", "1");
            env_notes.push("your system has no 32-bit libraries (/lib/ld-linux.so.2), so Proton runs in WoW64 mode (PROTON_USE_WOW64=1)".into());
        }
        if g.runner_kind == RunnerKind::Proton {
            if let Some(dir) = diagnose::proton_python_path(&g.runner, &self.paths.data) {
                // GE-Proton imports python-filelock, which Arch doesn't install by default.
                let mut pp = std::ffi::OsString::from(dir.as_os_str());
                if let Some(old) = std::env::var_os("PYTHONPATH").filter(|o| !o.is_empty()) {
                    pp.push(":");
                    pp.push(old);
                }
                cmd.env("PYTHONPATH", &pp);
                env_notes.push(format!(
                    "python-filelock isn't installed; using play_killer's built-in replacement ({}). Installing python-filelock is also fine.",
                    dir.join("filelock.py").display()
                ));
            }
        }
        for e in &game_env {
            cmd.env(&e.key, &e.value);
        }
        if !installer && tools.any() {
            cmd = tools.wrap(cmd);
            if !g.tools.gamescope && tools.gamescope {
                env_notes.push("Gamescope: on for games started from the 10-foot UI".into());
            }
            if overlay.is_some() {
                env_notes.push("in-game menu: Guide button".into());
            }
            env_notes.push(format!(
                "started through {}",
                crate::tools::Tool::ALL
                    .iter()
                    .filter(|t| tools.on(**t))
                    .map(|t| t.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        {
            use std::io::Write;
            let envs: Vec<String> = cmd
                .get_envs()
                .filter_map(|(k, v)| {
                    v.map(|v| format!("{}={}", k.to_string_lossy(), v.to_string_lossy()))
                })
                .collect();
            let args: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let _ = writeln!(
                log,
                "# play_killer {} — {}",
                env!("CARGO_PKG_VERSION"),
                library::format_date(library::now())
            );
            let _ = writeln!(log, "# game:    {}", g.name);
            if native {
                let _ = writeln!(log, "# runner:  Linux program (started directly)");
            } else {
                let _ = writeln!(
                    log,
                    "# runner:  {} ({})",
                    g.runner.display(),
                    g.runner_kind.label()
                );
                let _ = writeln!(log, "# prefix:  {}", g.prefix.display());
            }
            let _ = writeln!(
                log,
                "# command: {} {}",
                cmd.get_program().to_string_lossy(),
                args.join(" ")
            );
            let _ = writeln!(
                log,
                "# workdir: {}",
                cmd.get_current_dir()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default()
            );
            let _ = writeln!(log, "# env:     {}", envs.join(" "));
            for n in &env_notes {
                let _ = writeln!(log, "# note:    {}", n);
            }
            for p in &problems {
                let _ = writeln!(log, "# warning: {} → {}", p.what, p.fix);
            }
            let _ = writeln!(log, "#");
        }
        // A brand-new plain-Wine prefix is set up first, separately and with a time limit, so a hang
        // is caught. Mono/Gecko prompts are skipped there: they can sit hidden behind Wine's
        // "updating configuration" window and look like a hang (Wine offers them again when a
        // program actually needs them).
        let init = if direct && !runners::proton_prefix_ready(&g.prefix) {
            // `runinprefix` doesn't create Proton's prefix, so let Proton set it up first.
            let mut c = std::process::Command::new(g.runner.join("proton"));
            c.args(["run", "wineboot", "-u"]);
            for (k, v) in cmd.get_envs() {
                if let Some(v) = v {
                    c.env(k, v);
                }
            }
            if let Some(d) = cmd.get_current_dir() {
                c.current_dir(d);
            }
            let o1 = log
                .try_clone()
                .map_err(|e| io_problem("Couldn't open the log".into(), e))?;
            let o2 = log
                .try_clone()
                .map_err(|e| io_problem("Couldn't open the log".into(), e))?;
            c.stdin(Stdio::null()).stdout(o1).stderr(o2);
            {
                use std::io::Write;
                let _ = writeln!(
                    log,
                    "# step 1: creating the Proton prefix: {} run wineboot -u",
                    g.runner.join("proton").display()
                );
            }
            Some(c)
        } else if g.runner_kind == RunnerKind::Wine && !g.prefix.join("system.reg").exists() {
            let mut c = runners::wine_command(&g.runner);
            c.args(["wineboot", "--init"]).env("WINEPREFIX", &g.prefix);
            let overrides = match std::env::var("WINEDLLOVERRIDES") {
                Ok(v) if !v.is_empty() => format!("mscoree,mshtml=;{}", v),
                _ => "mscoree,mshtml=".to_string(),
            };
            c.env("WINEDLLOVERRIDES", overrides);
            if std::env::var_os("WINEDEBUG").is_none() {
                c.env("WINEDEBUG", "fixme-all");
            }
            let o1 = log
                .try_clone()
                .map_err(|e| io_problem("Couldn't open the log".into(), e))?;
            let o2 = log
                .try_clone()
                .map_err(|e| io_problem("Couldn't open the log".into(), e))?;
            c.stdin(Stdio::null()).stdout(o1).stderr(o2);
            {
                use std::io::Write;
                let _ = writeln!(log, "# step 1: creating the Wine prefix: {} wineboot --init  (WINEDLLOVERRIDES=mscoree,mshtml=)", g.runner.display());
            }
            Some(c)
        } else {
            None
        };
        let out = log
            .try_clone()
            .map_err(|e| io_problem("Couldn't open the log".into(), e))?;
        cmd.stdin(Stdio::null()).stdout(out).stderr(log);
        Ok(Prepared {
            cmd,
            log: log_path,
            warnings: problems,
            init,
            ws: wineserver_for(g),
            direct,
            overlay,
        })
    }

    /// The tools a launch really uses: the game's own, plus Gamescope when started from the
    /// 10-foot UI (Options › Gamescope (10-foot UI); skipped if it isn't installed),
    /// with the in-game menu's overlay helper inside Gamescope when that's switched on.
    fn launch_tools(&self, g: &Game, installer: bool) -> (crate::tools::Tools, Option<PathBuf>) {
        let mut tools = g.tools.clone();
        if installer {
            return (tools, None);
        }
        if self.tenfoot()
            && self.settings.tenfoot_gamescope
            && !tools.gamescope
            && runners::which("gamescope").is_some()
        {
            tools.gamescope = true;
        }
        if !(tools.gamescope && self.settings.ingame_menu && cfg!(target_os = "linux")) {
            return (tools, None);
        }
        let Ok(exe) = crate::shortcuts::self_exe() else {
            return (tools, None);
        };
        let sock = crate::overlay::socket_path(&g.id);
        tools.inside = vec![
            exe.to_string_lossy().into_owned(),
            "--overlay".into(),
            sock.to_string_lossy().into_owned(),
            "--".into(),
        ];
        (tools, Some(sock))
    }

    fn ensure_ia32(&mut self) {
        if self.ia32.is_none() {
            self.ia32 = Some(diagnose::probe_32bit(&self.paths.cache));
        }
    }

    /// Stop a running game or installer: SIGTERM its process group, then SIGKILL and
    /// `wineserver -k` a moment later.
    pub fn stop_run(&mut self, id: &str) {
        let Some(&pg) = self.pgids.get(id) else {
            self.toast("Nothing to stop yet — it's still starting", false);
            return;
        };
        self.stopping.insert(id.to_string());
        unsafe {
            libc::kill(-pg, libc::SIGTERM);
        }
        let ws = self.run_info.get(id).and_then(|i| i.ws.clone());
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(2));
            unsafe {
                libc::kill(-pg, libc::SIGKILL);
            }
            if let Some(w) = ws {
                w.kill();
            }
        });
        self.toast("Stopping…", false);
    }

    /// Show a detailed explanation of a failed run.
    fn show_failure(&mut self, title: String, code: Option<i32>, info: &RunInfo) {
        let text = fs::read(&info.log)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let mut problems =
            diagnose::explain(code, &text, info.kind, &info.prefix, self.ia32.flatten());
        problems.extend(info.warnings.iter().cloned());
        self.error(&title, failure_text(&problems, &info.log));
    }

    /// Show the end of a game's last log (details page → View log).
    pub fn show_log(&mut self, id: &str) {
        let Some(g) = self.library.get(id) else {
            return;
        };
        let path = self
            .paths
            .logs()
            .join(format!("{}.log", library::slug(&g.name)));
        let tail = diagnose::log_tail(&path, 14);
        let text = if tail.is_empty() {
            format!(
                "No log yet — it's written when the game runs.\n\n{}",
                path.display()
            )
        } else {
            format!("{}\n\n{}", path.display(), tail.join("\n"))
        };
        self.message_scroll = 0;
        self.modal = Some(Modal::Message {
            title: format!("Last log: {}", g.name),
            text,
            error: false,
        });
    }

    // ------------------------------------------------------------ add / edit form

    /// The category popup: `pick` = Some(labels checked for the game form), None = manage.
    pub fn open_categories(&mut self, pick: Option<Vec<String>>) {
        self.modal = Some(Modal::Categories { pick, sel: 0 });
    }

    /// Renames a category in the library, the sidebar's collapsed list and the open form.
    fn rename_category(&mut self, old: &str, new: &str) {
        self.library.rename_category(old, new);
        for c in self
            .settings
            .collapsed
            .iter_mut()
            .chain(self.form.categories.iter_mut())
        {
            if c.eq_ignore_ascii_case(old) {
                *c = new.to_string();
            }
        }
        if let Shelf::Cat(c) = &mut self.shelf {
            if c.eq_ignore_ascii_case(old) {
                *c = new.to_string();
            }
        }
        self.save_library();
        self.save_settings();
        self.toast(format!("Renamed \"{}\" to \"{}\"", old, new), false);
    }

    pub fn open_form(&mut self, edit: Option<&str>) {
        self.top_focus = None;
        let default_runner = self
            .settings
            .default_runner
            .as_ref()
            .and_then(|p| {
                self.runners
                    .iter()
                    .position(|r| &r.path == p && r.compatible())
            })
            .unwrap_or(0);
        self.form = match edit.and_then(|id| self.library.get(id)) {
            Some(g) => Form {
                editing: Some(g.id.clone()),
                name: g.name.clone(),
                installer: false,
                path: g.exe.display().to_string(),
                runner: if g.runner_kind == RunnerKind::Native {
                    self.runners.len()
                } else {
                    self.runners
                        .iter()
                        .position(|r| r.path == g.runner)
                        .unwrap_or(default_runner)
                },
                prefix: g.prefix.display().to_string(),
                args: g.args.clone(),
                rom: g
                    .rom
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                description: g.description.clone(),
                icon: g
                    .icon
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                categories: g.categories.clone(),
                focus: F_NAME,
            },
            None => Form {
                runner: default_runner,
                focus: F_PATH,
                ..Form::default()
            },
        };
        self.screen = Screen::Form;
    }

    fn form_action(&mut self, a: Action) {
        let focus = self.form.focus;
        match a {
            Action::Up | Action::BackTab | Action::Down | Action::Tab => {
                let rows = self.form_rows();
                let n = rows.len();
                let at = rows.iter().position(|&r| r == focus).unwrap_or(0);
                let up = matches!(a, Action::Up | Action::BackTab);
                self.form.focus = rows[if up { (at + n - 1) % n } else { (at + 1) % n }];
            }
            Action::Left | Action::Right => {
                let fwd = a == Action::Right;
                match focus {
                    F_TYPE if self.form.editing.is_none() => {
                        self.form.installer = !self.form.installer
                    }
                    F_RUNNER => {
                        // The last choice, after every Wine/Proton build, is Linux (native).
                        let n = self.runners.len() + 1;
                        self.form.runner = if fwd {
                            (self.form.runner + 1) % n
                        } else {
                            (self.form.runner + n - 1) % n
                        };
                    }
                    F_SAVE if !fwd => self.form.focus = F_CANCEL,
                    F_SAVE => self.form.focus = F_CANCEL,
                    F_CANCEL => self.form.focus = F_SAVE,
                    _ => {}
                }
            }
            Action::Char(c) => {
                if let Some(f) = self.form.field_mut(focus) {
                    f.push(c);
                }
            }
            Action::Backspace => {
                if let Some(f) = self.form.field_mut(focus) {
                    f.pop();
                }
            }
            Action::ClearLine => {
                if let Some(f) = self.form.field_mut(focus) {
                    f.clear();
                }
            }
            Action::Select => self.form_activate(),
            Action::Back => self.go_back(),
            Action::Options => self.modal = Some(Modal::Options),
            _ => {}
        }
    }

    fn picker_start(&self, current: &str) -> PathBuf {
        let p = PathBuf::from(shellexpand(current));
        if p.is_dir() {
            return p;
        }
        if let Some(parent) = p
            .parent()
            .filter(|d| d.is_dir() && !d.as_os_str().is_empty())
        {
            return parent.to_path_buf();
        }
        dirs::download_dir()
            .filter(|d| d.is_dir())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    fn form_activate(&mut self) {
        match self.form.focus {
            F_TYPE if self.form.editing.is_none() => self.form.installer = !self.form.installer,
            F_RUNNER => self.form.runner = (self.form.runner + 1) % (self.runners.len() + 1),
            F_PATH if self.form_native() => {
                self.modal = Some(Modal::AppPick {
                    found: crate::native::find_installed(),
                    sel: 0,
                })
            }
            F_PATH => {
                let start = self.picker_start(&self.form.path);
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::FormPath,
                    EXE_EXTS,
                    false,
                )));
            }
            F_ROM => {
                let exts = self.form_emulator().map(|e| e.exts).unwrap_or(&[]);
                let start = if self.form.rom.trim().is_empty() {
                    self.rom_start()
                } else {
                    self.picker_start(&self.form.rom)
                };
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::FormRom,
                    exts,
                    false,
                )));
            }
            F_SCAN => {
                let start = self.rom_start();
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::RomFolder,
                    &[],
                    true,
                )));
            }
            F_ICON => {
                let start = self.picker_start(&self.form.icon);
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::FormIcon,
                    IMG_EXTS,
                    false,
                )));
            }
            F_PREFIX => {
                let start = if self.form.prefix.is_empty() {
                    self.paths.prefixes()
                } else {
                    self.picker_start(&self.form.prefix)
                };
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::FormPrefix,
                    &[],
                    true,
                )));
            }
            F_CATS => self.open_categories(Some(self.form.categories.clone())),
            F_SAVE => self.form_submit(),
            F_CANCEL => self.go_back(),
            _ => self.form_action(Action::Down),
        }
    }

    /// The form's runner choice is Linux (native) rather than a Wine/Proton build.
    pub fn form_native(&self) -> bool {
        self.form.runner >= self.runners.len()
    }

    /// The emulator the form's Linux program is, if play_killer knows it.
    pub fn form_emulator(&self) -> Option<&'static crate::native::Emulator> {
        if !self.form_native() {
            return None;
        }
        crate::native::which_emulator(
            Path::new(&shellexpand(self.form.path.trim())),
            &self.form.args,
        )
    }

    /// The form rows in use: no Type row when editing, no Type or Prefix row for Linux; Game
    /// file and Add a folder only for emulators (Add a folder only when adding).
    pub fn form_rows(&self) -> Vec<usize> {
        let (editing, native) = (self.form.editing.is_some(), self.form_native());
        let emu = self.form_emulator().is_some();
        FORM_ORDER
            .into_iter()
            .filter(|&i| match i {
                F_TYPE => !editing && !native,
                F_PREFIX => !native,
                F_ROM => native && (emu || !self.form.rom.trim().is_empty()),
                F_SCAN => emu && !editing,
                _ => true,
            })
            .collect()
    }

    /// Where to start looking for game files.
    fn rom_start(&self) -> PathBuf {
        self.settings
            .rom_dir
            .clone()
            .filter(|d| d.is_dir())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    pub(crate) fn form_submit(&mut self) {
        let f = self.form.clone();
        let path = PathBuf::from(shellexpand(f.path.trim()));
        if self.form_native() {
            return self.form_submit_native(path);
        }
        if !path.is_file() {
            return self.error(
                "Missing file",
                if f.path.trim().is_empty() {
                    "Choose an executable or installer first.".to_string()
                } else {
                    format!("File not found:\n{}", path.display())
                },
            );
        }
        if let Some(r) = self.runners.get(f.runner).filter(|r| !r.compatible()) {
            let p = diagnose::arch_problem(r.kind, r.arch.unwrap_or(runners::Arch::Other(0)));
            return self.error(
                &format!("{} can't run on this PC", r.name),
                format!("{}\n   → Use ←/→ on the Wine/Proton row to pick another build. Builds for this PC are listed first.", p.what),
            );
        }
        let Some(runner) = self.runners.get(f.runner).cloned() else {
            return self.error(
                "No runner",
                "No Wine or Proton installation was found.\n\nInstall wine, or enable \"Proton downloads\" in Options and download GE-Proton.",
            );
        };
        let mut name = f.name.trim().to_string();
        if name.is_empty() {
            name = pretty_name(&path);
        }
        let prefix = if f.prefix.trim().is_empty() {
            self.paths.prefixes().join(library::slug(&name))
        } else {
            PathBuf::from(shellexpand(f.prefix.trim()))
        };
        let icon = Some(f.icon.trim())
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(shellexpand(s)));

        if let Some(id) = f.editing.clone() {
            if let Some(g) = self.library.get_mut(&id) {
                g.name = name.clone();
                g.exe = path;
                g.runner = runner.path.clone();
                g.runner_kind = runner.kind;
                g.prefix = prefix;
                g.args = f.args.trim().to_string();
                g.description = f.description.trim().to_string();
                g.categories = f.categories.clone();
                if g.icon != icon {
                    if let Some(p) = &icon {
                        self.images.invalidate(p);
                    }
                    g.icon = icon;
                }
            }
            self.save_library();
            self.detail_id = id;
            self.screen = Screen::Details;
            self.toast(format!("Saved {}", name), false);
            return;
        }

        let game = Game {
            id: library::new_id(),
            name: name.clone(),
            description: f.description.trim().to_string(),
            exe: path.clone(),
            args: f.args.trim().to_string(),
            runner: runner.path.clone(),
            runner_kind: runner.kind,
            prefix,
            icon,
            cover: None,
            added: library::now(),
            last_played: None,
            playtime_secs: 0,
            proton_direct: None,
            categories: f.categories.clone(),
            ..Default::default()
        };

        if f.installer {
            if self.installing.is_some() {
                return self.error("Busy", "Another installer is still running.");
            }
            self.ensure_ia32();
            let prepared = match self.prepare_run(&game, &path, "", true) {
                Ok(p) => p,
                Err(problems) => {
                    return self.error(
                        "Can't run the installer",
                        format!(
                            "play_killer checked the setup before starting and found:\n\n{}",
                            diagnose::describe(&problems)
                        ),
                    )
                }
            };
            let program = PathBuf::from(prepared.cmd.get_program());
            let mut cmd = prepared.cmd;
            let init = prepared.init;
            let ws = prepared.ws.clone();
            let log_path = prepared.log.clone();
            let ia32 = self.ia32.flatten();
            let needs32 = diagnose::needs_32bit_host(game.runner_kind, &game.runner);
            let kind = game.runner_kind;
            self.installing = Some(game.name.clone());
            self.installing_id = Some(game.id.clone());
            self.run_info.insert(
                game.id.clone(),
                RunInfo {
                    log: prepared.log,
                    warnings: prepared.warnings,
                    kind,
                    prefix: game.prefix.clone(),
                    ws: prepared.ws,
                    direct: prepared.direct,
                    run: Run::Game,
                },
            );
            self.screen = Screen::Library;
            self.toast(format!("Running installer for {}… finish it, then pick the game's .exe (Ctrl+K stops it)", game.name), false);
            let tx = self.tx.clone();
            let draft = Box::new(game);
            thread::spawn(move || {
                let id = draft.id.clone();
                if let Err(e) = run_prefix_init(
                    init,
                    &id,
                    &tx,
                    &ws,
                    &log_path,
                    kind,
                    &draft.prefix,
                    ia32,
                    needs32,
                ) {
                    let _ = tx.send(AppEvent::LaunchFailed {
                        game_id: id,
                        error: e,
                        installer: true,
                    });
                    return;
                }
                let started = Instant::now();
                match spawn_tracked(&mut cmd, &id, &tx) {
                    Ok(mut child) => {
                        let code = child.wait().ok().and_then(|s| s.code());
                        let _ = tx.send(AppEvent::InstallerExited {
                            draft,
                            code,
                            secs: started.elapsed().as_secs(),
                        });
                    }
                    Err(e) => {
                        let p = diagnose::explain_spawn(&e, &program, kind);
                        let _ = tx.send(AppEvent::LaunchFailed {
                            game_id: id,
                            error: diagnose::describe(&[p]),
                            installer: true,
                        });
                    }
                }
            });
        } else {
            let id = game.id.clone();
            self.library.games.push(game);
            self.save_library();
            self.auto_covers(vec![id.clone()]);
            self.filter.clear();
            self.select_game_id(&id);
            self.detail_id = id;
            self.detail_sel = 0;
            self.screen = Screen::Details;
            self.toast(format!("Added {}", name), false);
        }
    }

    /// Saves the form for a Linux program: a file, or a command found in PATH (`flatpak`).
    fn form_submit_native(&mut self, path: PathBuf) {
        let f = self.form.clone();
        let bare = path.parent() == Some(Path::new("")) && !path.as_os_str().is_empty();
        if f.path.trim().is_empty() {
            return self.error(
                "No program chosen",
                "Press Enter on Program to pick an installed emulator or app, or to browse for a program or AppImage.",
            );
        }
        if bare && runners::which(&path.to_string_lossy()).is_none() {
            return self.error(
                "Program not found",
                format!("`{}` isn't installed (it isn't in PATH).", path.display()),
            );
        }
        if !bare && !path.is_file() {
            return self.error(
                "Missing file",
                format!("File not found:\n{}", path.display()),
            );
        }
        let args = f.args.trim().to_string();
        let rom = Some(f.rom.trim())
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(shellexpand(s)));
        if let Some(r) = rom.as_ref().filter(|r| !r.is_file()) {
            return self.error(
                "Missing game file",
                format!("File not found:\n{}", r.display()),
            );
        }
        let mut name = f.name.trim().to_string();
        if let Some(r) = rom.as_ref().filter(|_| name.is_empty()) {
            name = crate::roms::clean_name(
                &r.file_stem()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default(),
            );
        }
        if name.is_empty() {
            name = match crate::native::flatpak_id(&path, &args) {
                Some(id) => id.rsplit('.').next().unwrap_or(&id).to_string(),
                None => {
                    let file = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if file.to_lowercase().ends_with(".appimage") {
                        crate::native::appimage_name(&file)
                    } else {
                        pretty_name(&path)
                    }
                }
            };
        }
        let icon = Some(f.icon.trim())
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(shellexpand(s)));
        let apply = |g: &mut Game| {
            g.name = name.clone();
            g.exe = path.clone();
            g.args = args.clone();
            g.rom = rom.clone();
            g.runner = PathBuf::new();
            g.runner_kind = RunnerKind::Native;
            g.prefix = PathBuf::new();
            g.description = f.description.trim().to_string();
            g.categories = f.categories.clone();
        };
        if let Some(id) = f.editing.clone() {
            if let Some(g) = self.library.get_mut(&id) {
                apply(g);
                if g.icon != icon {
                    if let Some(p) = &icon {
                        self.images.invalidate(p);
                    }
                    g.icon = icon;
                }
            }
            self.save_library();
            self.detail_id = id;
            self.screen = Screen::Details;
            return self.toast(format!("Saved {}", name), false);
        }
        let mut game = Game {
            id: library::new_id(),
            icon,
            added: library::now(),
            ..Default::default()
        };
        apply(&mut game);
        let id = game.id.clone();
        self.library.games.push(game);
        self.save_library();
        self.auto_covers(vec![id.clone()]);
        self.filter.clear();
        self.select_game_id(&id);
        self.detail_id = id;
        self.detail_sel = 0;
        self.screen = Screen::Details;
        self.toast(format!("Added {}", name), false);
    }

    fn remember_rom_dir(&mut self, dir: Option<&Path>) {
        if let Some(d) = dir.filter(|d| self.settings.rom_dir.as_deref() != Some(*d)) {
            self.settings.rom_dir = Some(d.to_path_buf());
            self.save_settings();
        }
    }

    /// Looks for the form's emulator's games in `dir` and lists them to add.
    fn scan_roms(&mut self, dir: &Path) -> Option<Modal> {
        let emulator = self.form_emulator()?;
        self.remember_rom_dir(Some(dir));
        let known: Vec<PathBuf> = self
            .library
            .games
            .iter()
            .filter_map(|g| g.rom.clone())
            .collect();
        let games = crate::roms::scan(dir, emulator.exts, &known);
        if games.is_empty() {
            self.error(
                "No games found",
                format!(
                    "No {} games that aren't in the library yet are in {} or the folders inside it (looked for .{}).",
                    emulator.name,
                    dir.display(),
                    emulator.exts.join(", .")
                ),
            );
            return self.modal.take();
        }
        Some(Modal::RomScan {
            emulator,
            picked: vec![true; games.len()],
            games,
            category: true,
            sel: 0,
        })
    }

    /// Adds the picked games of a folder, one entry each, using the form's emulator.
    fn add_rom_games(
        &mut self,
        emulator: &crate::native::Emulator,
        games: &[crate::roms::RomGame],
        category: bool,
    ) {
        let f = self.form.clone();
        let exe = PathBuf::from(shellexpand(f.path.trim()));
        let mut cats = f.categories.clone();
        if category && !cats.iter().any(|c| c == emulator.category) {
            cats.push(emulator.category.to_string());
        }
        let icon = Some(f.icon.trim())
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(shellexpand(s)));
        let mut first = None;
        let mut added = Vec::new();
        for rg in games {
            let g = Game {
                id: library::new_id(),
                name: rg.name.clone(),
                exe: exe.clone(),
                args: f.args.trim().to_string(),
                rom: Some(rg.path.clone()),
                runner_kind: RunnerKind::Native,
                categories: cats.clone(),
                icon: icon.clone(),
                added: library::now(),
                ..Default::default()
            };
            first.get_or_insert(g.id.clone());
            added.push(g.id.clone());
            self.library.games.push(g);
        }
        self.save_library();
        self.auto_covers(added);
        self.filter.clear();
        self.screen = Screen::Library;
        if let Some(id) = first {
            self.select_game_id(&id);
        }
        self.toast(
            format!(
                "Added {} {} game{}{}",
                games.len(),
                emulator.name,
                if games.len() == 1 { "" } else { "s" },
                if category {
                    format!(" under {}", emulator.category)
                } else {
                    String::new()
                }
            ),
            false,
        );
    }

    fn finish_install(&mut self, mut draft: Game, exe: PathBuf) {
        draft.exe = exe;
        let id = draft.id.clone();
        let name = draft.name.clone();
        self.library.games.push(draft);
        self.save_library();
        self.auto_covers(vec![id.clone()]);
        self.filter.clear();
        self.select_game_id(&id);
        self.detail_id = id;
        self.detail_sel = 0;
        self.screen = Screen::Details;
        self.toast(format!("Installed {}", name), false);
    }

    // ------------------------------------------------------------ options

    fn change_option(&mut self, fwd: bool) {
        let rows = self.option_rows();
        self.options_sel = self.options_sel.min(rows.len() - 1);
        match rows[self.options_sel] {
            OptRow::UiMode => {
                self.settings.default_ui_mode = self.settings.default_ui_mode.toggle();
                self.ui_mode = self.settings.default_ui_mode;
            }
            OptRow::Display => self.settings.display_style = self.settings.display_style.toggle(),
            OptRow::Sort => {
                let keep = self.selected_game().map(|g| g.id.clone());
                self.settings.sort = self.settings.sort.step(fwd);
                if let Some(id) = keep {
                    self.select_game_id(&id);
                }
            }
            OptRow::Sidebar => {
                self.settings.sidebar = !self.settings.sidebar;
                self.side_focus = false;
            }
            OptRow::Categories => self.open_categories(None),
            OptRow::Theme => {
                let themes = theme::all();
                let n = themes.len();
                let i = theme::index_of(&self.settings.theme);
                let i = if fwd { (i + 1) % n } else { (i + n - 1) % n };
                self.settings.theme = themes[i].name.into();
                self.theme = themes[i];
            }
            OptRow::Images => {
                self.settings.image_mode = if fwd {
                    self.settings.image_mode.next()
                } else {
                    self.settings.image_mode.prev()
                };
                self.images = Images::new(self.settings.image_mode, self.paths.cache.clone());
            }
            OptRow::ProtonDl => {
                self.settings.proton_downloads = !self.settings.proton_downloads;
                if !self.settings.proton_downloads && self.screen == Screen::Proton {
                    self.screen = Screen::Library;
                }
            }
            OptRow::Sgdb => {
                self.settings.steamgriddb = !self.settings.steamgriddb;
                if self.settings.steamgriddb && self.settings.steamgriddb_key.is_empty() {
                    self.toast(
                        "Add your SteamGridDB API key (steamgriddb.com → Preferences → API)",
                        false,
                    );
                }
            }
            OptRow::SgdbAuto => self.settings.auto_covers = !self.settings.auto_covers,
            OptRow::Updates => {
                self.settings.update_check = !self.settings.update_check;
                if self.settings.update_check {
                    self.check_updates(true);
                } else {
                    self.update = None;
                }
            }
            OptRow::SgdbFetch => {
                if fwd {
                    self.modal = None;
                    self.fetch_missing_covers();
                }
            }
            OptRow::SgdbKey => {
                self.modal = Some(Modal::TextEdit {
                    title: "SteamGridDB API key".into(),
                    value: self.settings.steamgriddb_key.clone(),
                    target: TextTarget::SgdbKey,
                    secret: true,
                });
            }
            OptRow::Controller => self.settings.controller = !self.settings.controller,
            OptRow::IngameMenu => self.settings.ingame_menu = !self.settings.ingame_menu,
            OptRow::TenfootGamescope => {
                self.settings.tenfoot_gamescope = !self.settings.tenfoot_gamescope
            }
            OptRow::Controls => {
                self.open_controls();
                self.modal = None;
            }
            OptRow::Themes => {
                if fwd {
                    self.open_themes();
                }
            }
            OptRow::Runners => {
                self.open_runners();
                self.modal = None;
            }
            OptRow::DefaultRunner => {
                let mut choices: Vec<Option<PathBuf>> = vec![None];
                choices.extend(self.runners.iter().map(|r| Some(r.path.clone())));
                let n = choices.len();
                let i = choices
                    .iter()
                    .position(|c| *c == self.settings.default_runner)
                    .unwrap_or(0);
                let i = if fwd { (i + 1) % n } else { (i + n - 1) % n };
                self.settings.default_runner = choices[i].clone();
            }
            OptRow::Rescan => {
                self.rescan_runners();
                self.toast(
                    format!("Found {} Wine/Proton runners", self.runners.len()),
                    false,
                );
            }
            OptRow::Close => {}
        }
        self.save_settings();
    }

    // ------------------------------------------------------------ modals

    fn modal_click(&mut self, m: Modal, h: Hit) -> Option<Modal> {
        match (m, h) {
            (Modal::Options, Hit::OptionRow(i)) => {
                self.options_sel = i;
                if self.option_rows().get(i) == Some(&OptRow::Close) {
                    return None;
                }
                self.change_option(true);
                if matches!(
                    self.option_rows().get(i),
                    Some(&OptRow::Controls) | Some(&OptRow::Runners)
                ) {
                    return None;
                }
                Some(Modal::Options)
            }
            (Modal::FilePicker(mut fp), Hit::ListRow(i)) => {
                if fp.sel == i {
                    return self.modal_action(Modal::FilePicker(fp), Action::Select);
                }
                fp.sel = i;
                Some(Modal::FilePicker(fp))
            }
            (
                Modal::OutPick {
                    target,
                    filter,
                    sel,
                    checked,
                },
                Hit::ListRow(i),
            ) => {
                let m = Modal::OutPick {
                    target,
                    filter,
                    sel: i,
                    checked,
                };
                if sel == i {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (Modal::ProfilePick { entries, sel }, Hit::ListRow(i)) => {
                let m = Modal::ProfilePick { entries, sel: i };
                if sel == i {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (Modal::TemplatePick { sel }, Hit::ListRow(i)) => {
                if sel == i {
                    self.modal_action(Modal::TemplatePick { sel: i }, Action::Select)
                } else {
                    Some(Modal::TemplatePick { sel: i })
                }
            }
            (Modal::Runtimes { id, checked, .. }, Hit::ListRow(i)) => {
                self.runtimes_action(id, checked, i, Action::Select)
            }
            (Modal::Categories { pick, sel }, Hit::ListRow(i)) => {
                let m = Modal::Categories { pick, sel: i };
                // pick mode toggles on the first click; manage mode renames on a second click
                if sel == i || matches!(&m, Modal::Categories { pick: Some(_), .. }) {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (Modal::PresetPick { entries, sel }, Hit::ListRow(i)) => {
                let m = Modal::PresetPick { entries, sel: i };
                if sel == i {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (
                Modal::RomScan {
                    emulator,
                    games,
                    picked,
                    category,
                    sel,
                },
                Hit::ListRow(i),
            ) => {
                let m = Modal::RomScan {
                    emulator,
                    games,
                    picked,
                    category,
                    sel: i,
                };
                if sel == i || i > 0 {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (Modal::AppPick { found, sel }, Hit::ListRow(i)) => {
                let m = Modal::AppPick { found, sel: i };
                if sel == i {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (
                Modal::ExePick {
                    draft,
                    candidates,
                    sel,
                },
                Hit::ListRow(i),
            ) => {
                let m = Modal::ExePick {
                    draft,
                    candidates,
                    sel: i,
                };
                if sel == i {
                    self.modal_action(m, Action::Select)
                } else {
                    Some(m)
                }
            }
            (
                Modal::ModInstall {
                    game_id,
                    staged,
                    strip,
                    ..
                },
                Hit::ModalButton(i),
            ) => self.mod_install_action(game_id, staged, strip, i, Action::Select),
            (Modal::Confirm { kind, .. }, Hit::ModalButton(i)) => {
                self.modal_action(Modal::Confirm { kind, sel: i }, Action::Select)
            }
            (m @ Modal::FilePicker(_), Hit::ModalButton(i))
            | (m @ Modal::TextEdit { .. }, Hit::ModalButton(i))
            | (m @ Modal::Message { .. }, Hit::ModalButton(i)) => {
                self.modal_action(m, if i == 0 { Action::Select } else { Action::Back })
            }
            (m, _) => Some(m),
        }
    }

    fn modal_action(&mut self, m: Modal, a: Action) -> Option<Modal> {
        match m {
            Modal::Options => {
                let n = self.option_rows().len();
                match a {
                    Action::Up => self.options_sel = (self.options_sel + n - 1) % n,
                    Action::Down | Action::Tab => self.options_sel = (self.options_sel + 1) % n,
                    Action::Left => self.change_option(false),
                    Action::Right => self.change_option(true),
                    Action::Select => {
                        if self.option_rows()[self.options_sel.min(n - 1)] == OptRow::Close {
                            return None;
                        }
                        self.change_option(true);
                        if matches!(
                            self.option_rows()[self.options_sel.min(n - 1)],
                            OptRow::Controls | OptRow::Runners | OptRow::Themes
                        ) {
                            return None;
                        }
                    }
                    Action::Back | Action::Options | Action::Quit => return None,
                    _ => {}
                }
                Some(Modal::Options)
            }
            Modal::Message { title, text, error } => {
                match a {
                    Action::Select | Action::Back | Action::Quit => return None,
                    Action::Up => self.message_scroll = self.message_scroll.saturating_sub(1),
                    Action::Down => self.message_scroll = self.message_scroll.saturating_add(1),
                    Action::PageUp => self.message_scroll = self.message_scroll.saturating_sub(10),
                    Action::PageDown => {
                        self.message_scroll = self.message_scroll.saturating_add(10)
                    }
                    Action::Home => self.message_scroll = 0,
                    _ => {}
                }
                Some(Modal::Message { title, text, error })
            }
            Modal::Confirm { kind, sel } => {
                let n = Modal::confirm_buttons(&kind).len();
                match a {
                    Action::Left | Action::Up | Action::BackTab => Some(Modal::Confirm {
                        kind,
                        sel: sel.saturating_sub(1),
                    }),
                    Action::Right | Action::Down | Action::Tab => Some(Modal::Confirm {
                        kind,
                        sel: (sel + 1).min(n - 1),
                    }),
                    Action::Back | Action::Quit => match kind {
                        ConfirmKind::DeleteCategory { pick, .. } => {
                            Some(Modal::Categories { pick, sel: 0 })
                        }
                        _ => None,
                    },
                    Action::Select => {
                        let label = Modal::confirm_buttons(&kind)[sel.min(n - 1)];
                        match (&kind, label) {
                            (ConfirmKind::DeleteCategory { pick, .. }, "Cancel") => {
                                return Some(Modal::Categories {
                                    pick: pick.clone(),
                                    sel: 0,
                                });
                            }
                            (_, "Cancel") => {}
                            (ConfirmKind::Uninstall { id, .. }, l) => {
                                let id = id.clone();
                                self.uninstall(&id, l.contains("prefix"));
                            }
                            (ConfirmKind::DeleteRunner { name, root, .. }, _) => {
                                let (name, root) = (name.clone(), root.clone());
                                self.removing_runner = Some(name.clone());
                                self.toast(format!("Removing {}…", name), false);
                                self.spawn(move || AppEvent::RunnerRemoved {
                                    name,
                                    result: runners::remove_runner(&root)
                                        .map_err(|e| e.to_string()),
                                });
                            }
                            (ConfirmKind::RestoreSave { game_id, path, .. }, _) => {
                                let (g, p) = (game_id.clone(), path.clone());
                                self.restore_save(&g, p);
                            }
                            (ConfirmKind::DeleteTheme(name), _) => {
                                let name = name.clone();
                                self.delete_theme(&name);
                            }
                            (ConfirmKind::DeleteBackup { game_id, path, .. }, _) => {
                                let (g, p) = (game_id.clone(), path.clone());
                                self.delete_backup(&g, &p);
                            }
                            (ConfirmKind::RemoveMod { game_id, index, .. }, _) => {
                                let (g, i) = (game_id.clone(), *index);
                                self.remove_mod(&g, i);
                            }
                            (ConfirmKind::PageEntry(row), l) => {
                                let row = row.clone();
                                self.page_entry_choice(row, l);
                            }
                            (ConfirmKind::DownloadForeign(asset), _) => {
                                let a = (**asset).clone();
                                self.start_download(a);
                            }
                            (ConfirmKind::DeleteCategory { name, pick }, l) => {
                                let mut pick = pick.clone();
                                if l == "Delete" {
                                    let name = name.clone();
                                    self.library.delete_category(&name);
                                    self.settings
                                        .collapsed
                                        .retain(|c| !c.eq_ignore_ascii_case(&name));
                                    if let Some(p) = pick.as_mut() {
                                        p.retain(|c| !c.eq_ignore_ascii_case(&name));
                                    }
                                    self.form
                                        .categories
                                        .retain(|c| !c.eq_ignore_ascii_case(&name));
                                    self.save_library();
                                    self.save_settings();
                                    self.fix_shelf();
                                    self.toast(
                                        format!(
                                            "Deleted category \"{}\" (its games are kept)",
                                            name
                                        ),
                                        false,
                                    );
                                }
                                return Some(Modal::Categories { pick, sel: 0 });
                            }
                            (ConfirmKind::DeletePreset(name), _) => {
                                match controls::delete_preset(&self.paths, name) {
                                    Ok(_) => {
                                        self.toast(format!("Deleted preset \"{}\"", name), false)
                                    }
                                    Err(e) => self.toast(format!("Delete failed: {}", e), true),
                                }
                            }
                            (ConfirmKind::RemoveRunner(asset), _) => {
                                match downloads::remove_installed(&self.paths, asset) {
                                    Ok(_) => self.toast("Runner deleted", false),
                                    Err(e) => self.toast(format!("Delete failed: {}", e), true),
                                }
                                self.rescan_runners();
                            }
                        }
                        None
                    }
                    _ => Some(Modal::Confirm { kind, sel }),
                }
            }
            Modal::TextEdit {
                title,
                mut value,
                target,
                secret,
            } => {
                match a {
                    Action::Char(c) => value.push(c),
                    Action::Backspace => {
                        value.pop();
                    }
                    Action::ClearLine => value.clear(),
                    Action::Back => {
                        return match target {
                            TextTarget::SgdbKey => Some(Modal::Options),
                            TextTarget::NewCategory { pick } => {
                                let sel = self.library.categories.len();
                                Some(Modal::Categories { pick, sel })
                            }
                            TextTarget::RenameCategory { pick, sel, .. } => {
                                Some(Modal::Categories { pick, sel })
                            }
                            TextTarget::Game(GameText::LaunchName { index: None, .. }) => {
                                self.toast("Launch option not added", false);
                                None
                            }
                            _ => None,
                        };
                    }
                    Action::Select => {
                        match target {
                            TextTarget::SgdbKey => {
                                self.settings.steamgriddb_key = value.trim().to_string();
                                self.save_settings();
                                self.toast("SteamGridDB key saved", false);
                                return Some(Modal::Options);
                            }
                            TextTarget::PresetName => {
                                let name = value.trim().to_string();
                                match controls::save_preset(&self.paths, &name, &self.controls) {
                                    Ok(_) => {
                                        self.controls.preset = name.clone();
                                        self.controls.modified = false;
                                        self.save_controls();
                                        self.toast(format!("Saved preset \"{}\"", name), false);
                                    }
                                    Err(e) => {
                                        self.toast(e.to_string(), true);
                                        return Some(Modal::TextEdit {
                                            title,
                                            value,
                                            target,
                                            secret,
                                        });
                                    }
                                }
                            }
                            TextTarget::SgdbSearch => {
                                if let Some(c) = self.covers.as_mut() {
                                    c.term = value.trim().to_string();
                                }
                                self.cover_search();
                            }
                            TextTarget::NewCategory { mut pick } => {
                                let Some(name) = self.library.add_category(&value) else {
                                    let sel = self.library.categories.len();
                                    return Some(Modal::Categories { pick, sel });
                                };
                                if let Some(p) = pick.as_mut() {
                                    if !p.iter().any(|c| c.eq_ignore_ascii_case(&name)) {
                                        p.push(name.clone());
                                    }
                                }
                                self.save_library();
                                let sel = self
                                    .library
                                    .categories
                                    .iter()
                                    .position(|c| *c == name)
                                    .unwrap_or(0);
                                return Some(Modal::Categories { pick, sel });
                            }
                            TextTarget::Game(t) => return self.game_text_done(t, title, value),
                            TextTarget::Theme(t) => return self.theme_text_done(t, title, value),
                            TextTarget::RenameCategory { old, mut pick, sel } => {
                                let new = value.trim().to_string();
                                if !new.is_empty() && new != old {
                                    self.rename_category(&old, &new);
                                    for list in pick.iter_mut() {
                                        for c in list.iter_mut() {
                                            if c.eq_ignore_ascii_case(&old) {
                                                *c = new.clone();
                                            }
                                        }
                                    }
                                }
                                return Some(Modal::Categories { pick, sel });
                            }
                        }
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::TextEdit {
                    title,
                    value,
                    target,
                    secret,
                })
            }
            Modal::OutPick {
                target,
                mut filter,
                mut sel,
                mut checked,
            } => {
                let items = out_items(&filter);
                let n = items.len().max(1);
                match a {
                    Action::Up => sel = (sel + n - 1) % n,
                    Action::Down => sel = (sel + 1) % n,
                    Action::PageUp => sel = sel.saturating_sub(10),
                    Action::PageDown => sel = (sel + 10).min(n - 1),
                    Action::Home => sel = 0,
                    Action::End => sel = n - 1,
                    Action::Char(c) => {
                        filter.push(c);
                        sel = 0;
                    }
                    Action::Backspace => {
                        filter.pop();
                        sel = 0;
                    }
                    Action::ClearLine => filter.clear(),
                    Action::Tab | Action::Edit => {
                        if let Some((Some(o), _)) = items.get(sel) {
                            if let Some(i) = checked.iter().position(|c| c == o) {
                                checked.remove(i);
                            } else {
                                checked.push(o.clone());
                            }
                        }
                    }
                    Action::Back | Action::Quit => return None,
                    Action::Select => {
                        let outs = if !checked.is_empty() {
                            checked
                        } else {
                            match items.get(sel) {
                                Some((Some(o), _)) => vec![o.clone()],
                                _ => vec![],
                            }
                        };
                        let b = binding_mut(&mut self.ig_profile, target);
                        b.outs = outs;
                        if b.outs.is_empty() {
                            b.mode = mapper::BindMode::Normal;
                        }
                        self.ig_save();
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::OutPick {
                    target,
                    filter,
                    sel,
                    checked,
                })
            }
            Modal::ProfilePick { entries, mut sel } => {
                let n = entries.len().max(1);
                match a {
                    Action::Up => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::PageUp => sel = sel.saturating_sub(10),
                    Action::PageDown => sel = (sel + 10).min(n - 1),
                    Action::Back | Action::Quit => return None,
                    Action::Select => {
                        if let Some((target, _, _)) = entries.get(sel).cloned() {
                            self.open_ingame(target);
                        }
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::ProfilePick { entries, sel })
            }
            Modal::TemplatePick { mut sel } => {
                let n = mapper::TEMPLATES.len();
                match a {
                    Action::Up => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::Back | Action::Quit => return None,
                    Action::Select => {
                        if let Some(mut p) = mapper::template(mapper::TEMPLATES[sel]) {
                            p.enabled = self.ig_profile.enabled;
                            self.ig_profile = p;
                            self.ig_save();
                            self.toast(
                                format!("Applied the \"{}\" template", mapper::TEMPLATES[sel]),
                                false,
                            );
                        }
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::TemplatePick { sel })
            }
            Modal::Runtimes { id, checked, sel } => self.runtimes_action(id, checked, sel, a),
            Modal::ModInstall {
                game_id,
                staged,
                strip,
                sel,
            } => self.mod_install_action(game_id, staged, strip, sel, a),
            Modal::Categories { mut pick, mut sel } => {
                // rows: every category, then "+ New category"
                let cats = self.library.categories.clone();
                let n = cats.len() + 1;
                sel = sel.min(n - 1);
                let cur = cats.get(sel).cloned();
                match a {
                    Action::Up | Action::BackTab => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::Home => sel = 0,
                    Action::End => sel = n - 1,
                    Action::Back | Action::Quit | Action::Options => {
                        return match pick {
                            Some(p) => {
                                // keep the user's category order
                                self.form.categories = cats
                                    .iter()
                                    .filter(|c| p.iter().any(|x| x.eq_ignore_ascii_case(c)))
                                    .cloned()
                                    .collect();
                                None
                            }
                            None => Some(Modal::Options),
                        };
                    }
                    Action::Select | Action::Char(' ') => match (cur, pick.as_mut()) {
                        (None, _) => {
                            return Some(Modal::TextEdit {
                                title: "New category".into(),
                                value: String::new(),
                                target: TextTarget::NewCategory { pick },
                                secret: false,
                            })
                        }
                        (Some(c), Some(p)) => {
                            if let Some(i) = p.iter().position(|x| x.eq_ignore_ascii_case(&c)) {
                                p.remove(i);
                            } else {
                                p.push(c);
                            }
                        }
                        (Some(c), None) => {
                            return Some(Modal::TextEdit {
                                title: format!("Rename category \"{}\"", c),
                                value: c.clone(),
                                target: TextTarget::RenameCategory { old: c, pick, sel },
                                secret: false,
                            })
                        }
                    },
                    Action::Edit | Action::Char('r') | Action::Proton => {
                        if let Some(c) = cur {
                            return Some(Modal::TextEdit {
                                title: format!("Rename category \"{}\"", c),
                                value: c.clone(),
                                target: TextTarget::RenameCategory { old: c, pick, sel },
                                secret: false,
                            });
                        }
                    }
                    Action::Add | Action::Char('n') => {
                        return Some(Modal::TextEdit {
                            title: "New category".into(),
                            value: String::new(),
                            target: TextTarget::NewCategory { pick },
                            secret: false,
                        })
                    }
                    Action::Delete | Action::Char('x') => {
                        if let Some(name) = cur {
                            return Some(Modal::Confirm {
                                kind: ConfirmKind::DeleteCategory { name, pick },
                                sel: 1,
                            });
                        }
                    }
                    Action::PrevTab | Action::NextTab | Action::PageUp | Action::PageDown => {
                        if let Some(c) = cur {
                            let dir = if matches!(a, Action::PrevTab | Action::PageUp) {
                                -1
                            } else {
                                1
                            };
                            self.library.move_category(&c, dir);
                            self.save_library();
                            if let Some(i) = self.library.categories.iter().position(|x| *x == c) {
                                sel = i;
                            }
                        }
                    }
                    _ => {}
                }
                Some(Modal::Categories { pick, sel })
            }
            Modal::PresetPick { entries, mut sel } => {
                let n = entries.len().max(1);
                match a {
                    Action::Up => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::Back | Action::Quit => return None,
                    Action::Delete | Action::Edit => {
                        if let Some(e) = entries.get(sel).filter(|e| !e.builtin) {
                            return Some(Modal::Confirm {
                                kind: ConfirmKind::DeletePreset(e.name.clone()),
                                sel: 1,
                            });
                        }
                        self.toast("Built-in presets can't be deleted", false);
                    }
                    Action::Select => {
                        if let Some(e) = entries.get(sel) {
                            self.load_preset(&e.name.clone());
                        }
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::PresetPick { entries, sel })
            }
            Modal::RomScan {
                emulator,
                games,
                mut picked,
                mut category,
                mut sel,
            } => {
                let n = games.len() + 2;
                match a {
                    Action::Up | Action::BackTab => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::PageUp => sel = sel.saturating_sub(10),
                    Action::PageDown => sel = (sel + 10).min(n - 1),
                    Action::Home => sel = 0,
                    Action::End => sel = n - 1,
                    Action::Back | Action::Quit => return None,
                    Action::Select | Action::Char(' ') if sel == 0 => {
                        let chosen: Vec<crate::roms::RomGame> = games
                            .iter()
                            .zip(&picked)
                            .filter(|(_, p)| **p)
                            .map(|(g, _)| g.clone())
                            .collect();
                        if chosen.is_empty() {
                            self.toast("Tick at least one game", true);
                        } else {
                            self.add_rom_games(emulator, &chosen, category);
                            return None;
                        }
                    }
                    Action::Select | Action::Char(' ') if sel == 1 => category = !category,
                    Action::Select | Action::Char(' ') => {
                        if let Some(p) = picked.get_mut(sel - 2) {
                            *p = !*p;
                        }
                    }
                    Action::Char('a') => {
                        let all = picked.iter().all(|p| *p);
                        picked.iter_mut().for_each(|p| *p = !all);
                    }
                    _ => {}
                }
                Some(Modal::RomScan {
                    emulator,
                    games,
                    picked,
                    category,
                    sel,
                })
            }
            Modal::AppPick { found, mut sel } => {
                let n = found.len() + 1; // + "Browse…"
                match a {
                    Action::Up | Action::BackTab => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::PageUp => sel = sel.saturating_sub(10),
                    Action::PageDown => sel = (sel + 10).min(n - 1),
                    Action::Home => sel = 0,
                    Action::End => sel = n - 1,
                    Action::Back | Action::Quit => return None,
                    Action::Select => {
                        let Some(fd) = found.get(sel) else {
                            let start = self.picker_start(&self.form.path);
                            return Some(Modal::FilePicker(FilePicker::new(
                                start,
                                PickTarget::FormPath,
                                &[],
                                false,
                            )));
                        };
                        self.form.path = fd.exe.display().to_string();
                        self.form.args = fd.args.clone();
                        if self.form.name.trim().is_empty() {
                            self.form.name = fd.name.clone();
                        }
                        self.form.focus = if fd.emulator.is_some() { F_ROM } else { F_ARGS };
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::AppPick { found, sel })
            }
            Modal::ExePick {
                draft,
                candidates,
                mut sel,
            } => {
                let n = candidates.len() + 1; // + "Browse…"
                match a {
                    Action::Up => sel = (sel + n - 1) % n,
                    Action::Down | Action::Tab => sel = (sel + 1) % n,
                    Action::PageUp => sel = sel.saturating_sub(10),
                    Action::PageDown => sel = (sel + 10).min(n - 1),
                    Action::Back => {
                        self.toast(
                            format!("{} was not added (its prefix was kept)", draft.name),
                            false,
                        );
                        return None;
                    }
                    Action::Select => {
                        if sel < candidates.len() {
                            self.finish_install(*draft, candidates[sel].clone());
                            return None;
                        }
                        let start = runners::drive_c(draft.runner_kind, &draft.prefix);
                        let start = if start.is_dir() {
                            start
                        } else {
                            draft.prefix.clone()
                        };
                        return Some(Modal::FilePicker(FilePicker::new(
                            start,
                            PickTarget::InstalledExe(draft),
                            EXE_EXTS,
                            false,
                        )));
                    }
                    _ => {}
                }
                Some(Modal::ExePick {
                    draft,
                    candidates,
                    sel,
                })
            }
            Modal::FilePicker(mut fp) => {
                let n = fp.entries.len();
                match a {
                    Action::Up if n > 0 => fp.sel = (fp.sel + n - 1) % n,
                    Action::Down | Action::Tab if n > 0 => fp.sel = (fp.sel + 1) % n,
                    Action::PageUp => fp.sel = fp.sel.saturating_sub(10),
                    Action::PageDown => fp.sel = (fp.sel + 10).min(n.saturating_sub(1)),
                    Action::Home => fp.sel = 0,
                    Action::End => fp.sel = n.saturating_sub(1),
                    Action::Left | Action::Backspace => {
                        if let Some(p) = fp.dir.parent().map(|p| p.to_path_buf()) {
                            fp.enter(p);
                        }
                    }
                    Action::Right => {
                        if let Some((_, p, true)) = fp.entries.get(fp.sel).cloned() {
                            fp.enter(p);
                        }
                    }
                    Action::Char('~') => {
                        if let Some(h) = dirs::home_dir() {
                            fp.enter(h);
                        }
                    }
                    Action::Char('.') if fp.dirs_only => {
                        let dir = fp.dir.clone();
                        return self.pick_done(fp.target, dir);
                    }
                    Action::Char(c) => {
                        let c = c.to_lowercase().next().unwrap_or(c);
                        let start = fp.sel + 1;
                        let found = (0..n)
                            .map(|k| (start + k) % n)
                            .find(|&k| fp.entries[k].0.to_lowercase().starts_with(c));
                        if let Some(k) = found {
                            fp.sel = k;
                        }
                    }
                    Action::Select => {
                        if let Some((_, p, is_dir)) = fp.entries.get(fp.sel).cloned() {
                            if is_dir {
                                fp.enter(p);
                            } else {
                                return self.pick_done(fp.target, p);
                            }
                        } else if fp.dirs_only {
                            let dir = fp.dir.clone();
                            return self.pick_done(fp.target, dir);
                        }
                    }
                    Action::Edit if fp.dirs_only => {
                        let dir = fp.dir.clone();
                        return self.pick_done(fp.target, dir);
                    }
                    Action::Back => {
                        if let PickTarget::InstalledExe(d) = fp.target {
                            self.toast(
                                format!("{} was not added (its prefix was kept)", d.name),
                                false,
                            );
                        }
                        return None;
                    }
                    _ => {}
                }
                Some(Modal::FilePicker(fp))
            }
        }
    }

    fn pick_done(&mut self, target: PickTarget, p: PathBuf) -> Option<Modal> {
        match target {
            PickTarget::FormPath => {
                let lower = p.to_string_lossy().to_lowercase();
                if self.form.name.trim().is_empty() {
                    self.form.name = pretty_name(&p);
                }
                if self.form.editing.is_none() && !self.form_native() {
                    let fname = p
                        .file_name()
                        .map(|f| f.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    self.form.installer = lower.ends_with(".msi")
                        || fname.contains("setup")
                        || fname.contains("install");
                }
                self.form.path = p.display().to_string();
                self.form.focus = F_RUNNER;
            }
            PickTarget::FormIcon => {
                self.form.icon = p.display().to_string();
                self.images.invalidate(&p);
            }
            PickTarget::FormRom => {
                // The name follows the game file unless it was typed in.
                let auto = self.form.name.trim().is_empty()
                    || self
                        .form_emulator()
                        .is_some_and(|e| self.form.name == e.name)
                    || Some(self.form.name.trim())
                        == Path::new(self.form.rom.trim())
                            .file_stem()
                            .map(|s| crate::roms::clean_name(&s.to_string_lossy()))
                            .as_deref();
                if auto {
                    self.form.name = crate::roms::clean_name(
                        &p.file_stem()
                            .map(|s| s.to_string_lossy())
                            .unwrap_or_default(),
                    );
                }
                self.form.rom = p.display().to_string();
                self.remember_rom_dir(p.parent());
                self.form.focus = F_SAVE;
            }
            PickTarget::RomFolder => return self.scan_roms(&p),
            PickTarget::FormPrefix => self.form.prefix = p.display().to_string(),
            PickTarget::InstalledExe(draft) => self.finish_install(*draft, p),
            PickTarget::Game(t) => return self.game_pick_done(t, p),
        }
        None
    }

    // ------------------------------------------------------------ proton downloads

    pub fn open_proton(&mut self) {
        if !self.settings.proton_downloads {
            return self.open_runners();
        }
        self.top_focus = None;
        self.screen = Screen::Proton;
        if self.proton.tab == INSTALLED_TAB {
            self.measure_runners();
        } else {
            self.fetch_releases(self.proton.tab, false);
        }
    }

    /// The Wine & Proton screen on its "Installed" tab.
    pub fn open_runners(&mut self) {
        self.top_focus = None;
        self.screen = Screen::Proton;
        self.proton.tab = INSTALLED_TAB;
        self.proton.sel = 0;
        self.rescan_runners();
        self.measure_runners();
    }

    /// Tabs shown on the Wine & Proton screen (download sources only when downloads are on).
    pub fn proton_tabs(&self) -> Vec<usize> {
        if self.settings.proton_downloads {
            (0..=INSTALLED_TAB).collect()
        } else {
            vec![INSTALLED_TAB]
        }
    }

    fn measure_runners(&mut self) {
        let roots: Vec<PathBuf> = self
            .runners
            .iter()
            .filter(|r| r.base.is_some())
            .map(|r| r.root.clone())
            .collect();
        self.spawn(move || {
            AppEvent::RunnerSizes(
                roots
                    .iter()
                    .map(|r| (r.clone(), runners::dir_size(r)))
                    .collect(),
            )
        });
    }

    /// Games whose runner is `r`.
    pub fn games_using(&self, r: &Runner) -> Vec<String> {
        self.library
            .games
            .iter()
            .filter(|g| g.runner == r.path)
            .map(|g| g.name.clone())
            .collect()
    }

    fn confirm_delete_runner(&mut self) {
        let Some(r) = self.runners.get(self.proton.sel).cloned() else {
            return;
        };
        match runners::removable_root(&r) {
            Err(why) => self.toast(format!("{} can't be removed here: {}", r.name, why), false),
            Ok(root) => {
                let busy = self
                    .library
                    .games
                    .iter()
                    .any(|g| g.runner == r.path && self.running.contains_key(&g.id))
                    || self.installing_id.is_some();
                if busy {
                    return self.toast(
                        format!(
                            "{} is in use by a running game or installer — stop it first",
                            r.name
                        ),
                        true,
                    );
                }
                let games = self.games_using(&r);
                self.modal = Some(Modal::Confirm {
                    kind: ConfirmKind::DeleteRunner {
                        name: r.name.clone(),
                        root,
                        games,
                    },
                    sel: 1,
                });
            }
        }
    }

    fn fetch_releases(&mut self, tab: usize, force: bool) {
        if self.proton.fetching[tab] || (!force && matches!(self.proton.lists[tab], Some(Ok(_)))) {
            return;
        }
        self.proton.fetching[tab] = true;
        self.spawn(move || {
            AppEvent::ReleasesFetched(
                tab,
                downloads::fetch_assets(&SOURCES[tab]).map_err(|e| e.to_string()),
            )
        });
    }

    /// Downloads for the current source: builds for this PC's CPU first, then other CPUs.
    pub fn proton_assets(&self) -> Vec<Asset> {
        if self.proton.tab >= SOURCES.len() {
            return Vec::new();
        }
        let mut v = match &self.proton.lists[self.proton.tab] {
            Some(Ok(v)) => v.clone(),
            _ => Vec::new(),
        };
        v.sort_by_key(|a| !a.arch().runs_here());
        v
    }

    pub fn job_for(&self, asset: &str) -> Option<downloads::Job> {
        self.jobs
            .iter()
            .filter_map(|j| j.lock().ok().map(|g| g.clone()))
            .find(|j| j.asset == asset)
    }

    fn proton_download(&mut self) {
        let Some(asset) = self.proton_assets().get(self.proton.sel).cloned() else {
            return;
        };
        if self.installed.contains_key(&asset.name) {
            self.toast(format!("{} is already installed", asset.tag), false);
            return;
        }
        if !asset.arch().runs_here() {
            self.modal = Some(Modal::Confirm {
                kind: ConfirmKind::DownloadForeign(Box::new(asset)),
                sel: 1,
            });
            return;
        }
        self.start_download(asset);
    }

    fn start_download(&mut self, asset: Asset) {
        if self.installed.contains_key(&asset.name) {
            self.toast(format!("{} is already installed", asset.tag), false);
            return;
        }
        if self
            .job_for(&asset.name)
            .map(|j| j.active())
            .unwrap_or(false)
        {
            return;
        }
        self.jobs
            .retain(|j| j.lock().map(|g| g.asset != asset.name).unwrap_or(true));
        let kind = SOURCES[self.proton.tab].kind;
        self.toast(format!("Downloading {}…", asset.tag), false);
        let job = downloads::start(asset, kind, self.paths.clone(), self.tx.clone());
        self.jobs.push(job);
    }

    fn set_proton_tab(&mut self, tab: usize) {
        self.proton.tab = tab;
        self.proton.sel = 0;
        if tab == INSTALLED_TAB {
            self.rescan_runners();
            self.measure_runners();
        } else {
            self.fetch_releases(tab, false);
        }
    }

    fn proton_action(&mut self, a: Action) {
        let installed = self.proton.tab == INSTALLED_TAB;
        let n = if installed {
            self.runners.len()
        } else {
            self.proton_assets().len()
        };
        let tabs = self.proton_tabs();
        let ti = tabs.iter().position(|t| *t == self.proton.tab).unwrap_or(0);
        match a {
            Action::Left | Action::PrevTab | Action::BackTab => {
                let t = tabs[(ti + tabs.len() - 1) % tabs.len()];
                self.set_proton_tab(t);
            }
            Action::Right | Action::NextTab | Action::Tab => {
                let t = tabs[(ti + 1) % tabs.len()];
                self.set_proton_tab(t);
            }
            Action::Select | Action::Delete | Action::Edit if installed => {
                self.confirm_delete_runner()
            }
            Action::Refresh if installed => {
                self.rescan_runners();
                self.measure_runners();
            }
            Action::Up => self.proton.sel = self.proton.sel.saturating_sub(1),
            Action::Down => self.proton.sel = (self.proton.sel + 1).min(n.saturating_sub(1)),
            Action::PageUp => self.proton.sel = self.proton.sel.saturating_sub(10),
            Action::PageDown => self.proton.sel = (self.proton.sel + 10).min(n.saturating_sub(1)),
            Action::Home => self.proton.sel = 0,
            Action::End => self.proton.sel = n.saturating_sub(1),
            Action::Select => self.proton_download(),
            Action::Delete | Action::Edit => {
                if let Some(asset) = self.proton_assets().get(self.proton.sel) {
                    if self.installed.contains_key(&asset.name) {
                        self.modal = Some(Modal::Confirm {
                            kind: ConfirmKind::RemoveRunner(asset.name.clone()),
                            sel: 1,
                        });
                    }
                }
            }
            Action::Refresh => self.fetch_releases(self.proton.tab, true),
            Action::Back | Action::Quit | Action::Proton => self.screen = Screen::Library,
            Action::Options => self.modal = Some(Modal::Options),
            _ => {}
        }
    }

    // ------------------------------------------------------------ SteamGridDB covers

    pub fn open_covers(&mut self, id: &str) {
        if !self.settings.steamgriddb {
            return;
        }
        let Some(g) = self.library.get(id) else {
            return;
        };
        if self.settings.steamgriddb_key.trim().is_empty() {
            self.modal = Some(Modal::TextEdit {
                title: "SteamGridDB API key (needed for custom covers)".into(),
                value: String::new(),
                target: TextTarget::SgdbKey,
                secret: true,
            });
            return;
        }
        self.covers = Some(CoverPicker {
            game_id: id.to_string(),
            term: g.name.clone(),
            stage: CoverStage::Games,
            kind: ImageKind::Cover,
            games: vec![],
            chosen: None,
            images: vec![],
            sel: 0,
            game_sel: 0,
            loading: false,
            applying: false,
            error: None,
            thumbs: HashMap::new(),
            pending: HashSet::new(),
        });
        self.screen = Screen::Covers;
        self.cover_search();
    }

    fn cover_search(&mut self) {
        let key = self.settings.steamgriddb_key.clone();
        let Some(c) = self.covers.as_mut() else {
            return;
        };
        c.stage = CoverStage::Games;
        c.loading = true;
        c.error = None;
        c.games.clear();
        c.game_sel = 0;
        let term = c.term.clone();
        self.spawn(move || {
            let r = sgdb::search(&key, &term).map_err(|e| e.to_string());
            AppEvent::SgdbSearch(term, r)
        });
    }

    fn cover_load_images(&mut self) {
        let key = self.settings.steamgriddb_key.clone();
        let Some(c) = self.covers.as_mut() else {
            return;
        };
        let Some(g) = c.chosen.clone() else { return };
        c.stage = CoverStage::Images;
        c.loading = true;
        c.error = None;
        c.images.clear();
        c.sel = 0;
        let kind = c.kind;
        let gid = c.game_id.clone();
        self.spawn(move || {
            AppEvent::SgdbImages(
                gid,
                kind,
                sgdb::images(&key, g.id, kind).map_err(|e| e.to_string()),
            )
        });
    }

    fn set_cover_kind(&mut self, kind: ImageKind) {
        let reload = match self.covers.as_mut() {
            Some(c) if c.kind != kind => {
                c.kind = kind;
                c.chosen.is_some()
            }
            _ => false,
        };
        if reload {
            self.cover_load_images();
        }
    }

    fn covers_action(&mut self, a: Action) {
        let Some(c) = self.covers.as_mut() else {
            self.screen = Screen::Details;
            return;
        };
        if c.applying {
            return;
        }
        match (c.stage, a) {
            (_, Action::Back) => self.go_back(),
            (_, Action::Search) => {
                self.modal = Some(Modal::TextEdit {
                    title: "Search SteamGridDB".into(),
                    value: c.term.clone(),
                    target: TextTarget::SgdbSearch,
                    secret: false,
                });
            }
            (_, Action::NextTab)
            | (_, Action::PrevTab)
            | (_, Action::Tab)
            | (_, Action::BackTab) => {
                let k = if c.kind == ImageKind::Cover {
                    ImageKind::Icon
                } else {
                    ImageKind::Cover
                };
                self.set_cover_kind(k);
            }
            (CoverStage::Games, Action::Up) => c.game_sel = c.game_sel.saturating_sub(1),
            (CoverStage::Games, Action::Down) => {
                c.game_sel = (c.game_sel + 1).min(c.games.len().saturating_sub(1))
            }
            (CoverStage::Games, Action::Select) => {
                if let Some(g) = c.games.get(c.game_sel).cloned() {
                    c.chosen = Some(g);
                    self.cover_load_images();
                }
            }
            (CoverStage::Images, Action::Up) | (CoverStage::Images, Action::Left) => {
                c.sel = c.sel.saturating_sub(1)
            }
            (CoverStage::Images, Action::Down) | (CoverStage::Images, Action::Right) => {
                c.sel = (c.sel + 1).min(c.images.len().saturating_sub(1))
            }
            (CoverStage::Images, Action::PageUp) => c.sel = c.sel.saturating_sub(10),
            (CoverStage::Images, Action::PageDown) => {
                c.sel = (c.sel + 10).min(c.images.len().saturating_sub(1))
            }
            (CoverStage::Images, Action::Select) => {
                if let Some(img) = c.images.get(c.sel).cloned() {
                    c.applying = true;
                    let kind = c.kind;
                    let gid = c.game_id.clone();
                    let dir = match kind {
                        ImageKind::Cover => self.paths.covers(),
                        ImageKind::Icon => self.paths.icons(),
                    };
                    let dest = dir.join(format!("{}-{}.{}", gid, img.id, sgdb::ext_of(&img.url)));
                    self.spawn(move || {
                        let result = downloads::download_to(&img.url, &dest, &[], |_, _| {})
                            .map(|_| dest)
                            .map_err(|e| e.to_string());
                        AppEvent::SgdbApplied {
                            game_id: gid,
                            kind,
                            result,
                        }
                    });
                }
            }
            (_, Action::Options) => self.modal = Some(Modal::Options),
            _ => {}
        }
    }

    /// Kick off a thumbnail download for the highlighted SteamGridDB image.
    fn request_thumb(&mut self) {
        let Some(c) = self.covers.as_mut() else {
            return;
        };
        if c.stage != CoverStage::Images {
            return;
        }
        let Some(img) = c.images.get(c.sel) else {
            return;
        };
        let url = if img.thumb.is_empty() {
            img.url.clone()
        } else {
            img.thumb.clone()
        };
        if c.thumbs.contains_key(&url) || c.pending.contains(&url) {
            return;
        }
        c.pending.insert(url.clone());
        let dest = self
            .paths
            .thumbs()
            .join(format!("{}.{}", img.id, sgdb::ext_of(&url)));
        if dest.is_file() {
            c.thumbs.insert(url, dest);
            return;
        }
        self.spawn(move || {
            let r = downloads::download_to(&url, &dest, &[], |_, _| {})
                .map(|_| dest)
                .map_err(|e| e.to_string());
            AppEvent::SgdbThumb(url, r)
        });
    }

    pub fn current_thumb(&self) -> Option<PathBuf> {
        let c = self.covers.as_ref()?;
        let img = c.images.get(c.sel)?;
        let url = if img.thumb.is_empty() {
            &img.url
        } else {
            &img.thumb
        };
        c.thumbs.get(url).cloned()
    }

    // ------------------------------------------------------------ background events

    pub fn on_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::MapperStatus { game_id, result } => match result {
                Ok(msg) => self.toast(format!("Controller: {}", msg), false),
                Err(e) => {
                    if self.mapper_game.as_deref() == Some(game_id.as_str()) {
                        self.mapper_game = None;
                        self.controller_suspended = false;
                    }
                    self.toast(format!("Remapping off for this session: {}", e), true);
                }
            },
            AppEvent::MapperStdin(id, stdin) => {
                if self.running.contains_key(&id) {
                    self.mapper_stdin = Some(stdin);
                }
            }
            AppEvent::MenuPad(id, sig) => {
                if self.running.contains_key(&id) {
                    self.guide_pad(sig.input, sig.repeat);
                }
            }
            AppEvent::OverlayConnected(id, stream) => {
                if self.running.contains_key(&id) {
                    self.overlays.insert(id, stream);
                }
            }
            AppEvent::RunnerSizes(v) => self.runner_sizes.extend(v),
            AppEvent::RunnerRemoved { name, result } => {
                self.removing_runner = None;
                self.rescan_runners();
                if let Some(d) = &self.settings.default_runner {
                    if !self.runners.iter().any(|r| &r.path == d) {
                        self.settings.default_runner = None;
                        self.save_settings();
                    }
                }
                self.proton.sel = self.proton.sel.min(self.runners.len().saturating_sub(1));
                match result {
                    Ok(()) => self.toast(format!("Removed {}", name), false),
                    Err(e) => self.error("Couldn't remove the runner", format!("{}: {}\n\nCheck the folder's ownership/permissions, or remove it by hand.", name, e)),
                }
            }
            AppEvent::Started { id, pgid } => {
                self.pgids.insert(id, pgid);
            }
            AppEvent::Busy { id, label } => match label {
                Some(l) => {
                    self.busy.insert(id, (l, Instant::now()));
                }
                None => {
                    self.busy.remove(&id);
                }
            },
            AppEvent::LaunchFailed {
                game_id,
                error,
                installer,
            } => {
                self.running.remove(&game_id);
                self.run_info.remove(&game_id);
                self.pgids.remove(&game_id);
                self.busy.remove(&game_id);
                self.game_ended(&game_id);
                if installer {
                    self.installing = None;
                    self.installing_id = None;
                }
                if self.mapper_game.as_deref() == Some(game_id.as_str()) {
                    self.mapper_game = None;
                    self.controller_suspended = false;
                }
                if self.stopping.remove(&game_id) {
                    return self.toast("Stopped", false);
                }
                self.error(
                    if installer {
                        "The installer couldn't be started"
                    } else {
                        "The game couldn't be started"
                    },
                    error,
                );
            }
            AppEvent::ReleasesFetched(tab, res) => {
                self.proton.fetching[tab] = false;
                self.proton.lists[tab] = Some(res);
            }
            AppEvent::RunnerInstalled(tag, res) => {
                self.rescan_runners();
                match res {
                    Ok(_) => self.toast(format!("{} installed and ready to use", tag), false),
                    Err(e) => self.toast(format!("{} failed: {}", tag, e), true),
                }
            }
            AppEvent::ModStaged { game_id, result } => self.mod_staged(game_id, result),
            AppEvent::SavesFound { game_id, dirs } => self.saves_found(game_id, dirs),
            AppEvent::SavesDone {
                game_id,
                result,
                quiet,
            } => self.saves_done(game_id, result, quiet),
            AppEvent::ModsDone { game_id, result } => self.mods_done(game_id, result),
            AppEvent::GameExited { id, secs, code } => {
                self.running.remove(&id);
                self.pgids.remove(&id);
                self.game_ended(&id);
                let stopped = self.stopping.remove(&id);
                if self.mapper_game.as_deref() == Some(id.as_str()) {
                    self.mapper_game = None;
                    self.controller_suspended = false;
                }
                if let Some(label) = self.tool_runs.remove(&id) {
                    let info = self.run_info.remove(&id);
                    return match (code, info) {
                        _ if stopped => self.toast(format!("{} stopped", label), false),
                        (Some(0), _) => self.toast(format!("{} closed", label), false),
                        (c, Some(info)) if secs < 30 => {
                            let title = match c {
                                Some(c) => {
                                    format!("{} stopped right away (exit code {})", label, c)
                                }
                                None => format!("{} was killed right after starting", label),
                            };
                            self.show_failure(title, c, &info)
                        }
                        (c, _) => self.toast(
                            format!(
                                "{} exited{}",
                                label,
                                c.map(|c| format!(" with code {}", c)).unwrap_or_default()
                            ),
                            c.is_some(),
                        ),
                    };
                }
                let name = match self.library.get_mut(&id) {
                    Some(g) => {
                        g.playtime_secs += secs;
                        g.name.clone()
                    }
                    None => return,
                };
                self.save_library();
                if secs >= 5 {
                    self.auto_backup(&id);
                }
                let info = self.run_info.remove(&id);
                if stopped {
                    return self.toast(format!("{} stopped", name), false);
                }
                // Proton's steam.exe helper couldn't start the program (typically one that asks
                // for admin rights): remember to start this game directly and try once more.
                if let Some(i) = info.as_ref().filter(|i| {
                    i.kind == RunnerKind::Proton && !i.direct && code != Some(0) && secs < 30
                }) {
                    let log = fs::read(&i.log)
                        .map(|b| String::from_utf8_lossy(&b).to_lowercase())
                        .unwrap_or_default();
                    if log.contains("failed to create process") && !log.contains("ld-linux.so.2") {
                        if let Some(g) = self.library.get_mut(&id) {
                            g.proton_direct = Some(true);
                        }
                        self.save_library();
                        self.toast(
                            format!("Proton's Steam helper couldn't start {} — starting it directly instead (remembered for next time)", name),
                            false,
                        );
                        return self.launch_run(&id, i.run.clone());
                    }
                }
                match (code, info) {
                    (Some(0), _) => self.toast(format!("{} closed after {}", name, library::format_duration(secs.max(1))), false),
                    // A quick non-zero exit means it never really started: explain why.
                    (c, Some(info)) if secs < 30 => {
                        let title = match c {
                            Some(c) => format!("{} stopped right away (exit code {})", name, c),
                            None => format!("{} was killed right after starting", name),
                        };
                        self.show_failure(title, c, &info)
                    }
                    (Some(c), _) => self.toast(format!("{} exited with code {} after {} (open the game and choose View last log)", name, c, library::format_duration(secs)), false),
                    (None, _) => self.toast(format!("{} closed after {}", name, library::format_duration(secs.max(1))), false),
                }
            }
            AppEvent::InstallerExited { draft, code, secs } => {
                self.installing = None;
                self.installing_id = None;
                self.pgids.remove(&draft.id);
                if self.stopping.remove(&draft.id) {
                    self.run_info.remove(&draft.id);
                    return self.toast(
                        format!("Installer for {} stopped (its prefix was kept)", draft.name),
                        false,
                    );
                }
                let root = runners::drive_c(draft.runner_kind, &draft.prefix);
                let candidates = runners::scan_executables(&root);
                let info = self.run_info.remove(&draft.id);
                if code != Some(0) && candidates.is_empty() && secs < 30 {
                    if let Some(info) = info {
                        let title = match code {
                            Some(c) => format!(
                                "The installer for {} stopped right away (exit code {})",
                                draft.name, c
                            ),
                            None => format!(
                                "The installer for {} was killed right after starting",
                                draft.name
                            ),
                        };
                        return self.show_failure(title, code, &info);
                    }
                }
                if let Some(c) = code.filter(|c| *c != 0) {
                    self.toast(format!("Installer exited with code {} — pick the installed program if it finished", c), true);
                }
                self.modal = Some(if candidates.is_empty() {
                    let start = if root.is_dir() {
                        root
                    } else {
                        draft.prefix.clone()
                    };
                    Modal::FilePicker(FilePicker::new(
                        start,
                        PickTarget::InstalledExe(draft),
                        EXE_EXTS,
                        false,
                    ))
                } else {
                    Modal::ExePick {
                        draft,
                        candidates,
                        sel: 0,
                    }
                });
            }
            AppEvent::SgdbSearch(term, res) => {
                let mut auto = false;
                if let Some(c) = self.covers.as_mut().filter(|c| c.term == term) {
                    c.loading = false;
                    match res {
                        Ok(games) if games.is_empty() => {
                            c.error = Some(format!(
                                "No SteamGridDB results for \"{}\". Press / to search again.",
                                term
                            ))
                        }
                        Ok(games) => {
                            auto = games.len() == 1;
                            c.games = games;
                            if auto {
                                c.chosen = c.games.first().cloned();
                            }
                        }
                        Err(e) => c.error = Some(e),
                    }
                }
                if auto {
                    self.cover_load_images();
                }
            }
            AppEvent::SgdbImages(gid, kind, res) => {
                if let Some(c) = self
                    .covers
                    .as_mut()
                    .filter(|c| c.game_id == gid && c.kind == kind)
                {
                    c.loading = false;
                    match res {
                        Ok(v) if v.is_empty() => {
                            c.error = Some(format!(
                                "No {} found for this game.",
                                kind.label().to_lowercase()
                            ))
                        }
                        Ok(v) => c.images = v,
                        Err(e) => c.error = Some(e),
                    }
                }
            }
            AppEvent::SgdbThumb(url, res) => {
                if let Some(c) = self.covers.as_mut() {
                    c.pending.remove(&url);
                    if let Ok(p) = res {
                        c.thumbs.insert(url, p);
                    }
                }
            }
            AppEvent::UpdateChecked { result, manual } => {
                if !self.settings.update_check {
                    return;
                }
                match result {
                    Ok(r) => {
                        self.settings.update_checked = library::now();
                        self.save_settings();
                        match (&r, manual) {
                            (Some(rel), _) => self.toast(
                                format!("play_killer {} is available: {}", rel.version, rel.url),
                                false,
                            ),
                            (None, true) => self.toast(
                                format!(
                                    "play_killer {} is the newest version",
                                    env!("CARGO_PKG_VERSION")
                                ),
                                false,
                            ),
                            (None, false) => {}
                        }
                        self.update = r;
                    }
                    Err(e) if manual => {
                        self.toast(format!("Couldn't check for updates: {}", e), true)
                    }
                    Err(_) => {}
                }
            }
            AppEvent::AutoCover { game_id, result } => {
                self.cover_busy = false;
                match result {
                    Ok(Some(path)) => {
                        let mut used = false;
                        if let Some(g) = self.library.get_mut(&game_id) {
                            if g.cover.is_none() {
                                g.cover = Some(path.clone());
                                used = true;
                            }
                        }
                        if used {
                            self.images.invalidate(&path);
                            self.save_library();
                            if let Some(r) = self.cover_run.as_mut() {
                                r.0 += 1;
                            }
                        } else {
                            let _ = fs::remove_file(&path);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        let rejected = e == sgdb::KEY_REJECTED;
                        if rejected || self.cover_run.is_some() || self.cover_queue.is_empty() {
                            self.toast(format!("Couldn't fetch a cover: {}", e), true);
                        }
                        if rejected {
                            self.cover_queue.clear();
                        }
                    }
                }
                if let Some(r) = self.cover_run.as_mut() {
                    r.1 += 1;
                }
                self.next_cover();
            }
            AppEvent::SgdbApplied {
                game_id,
                kind,
                result,
            } => {
                if let Some(c) = self.covers.as_mut() {
                    c.applying = false;
                }
                match result {
                    Ok(path) => {
                        self.images.invalidate(&path);
                        let mut old = None;
                        if let Some(g) = self.library.get_mut(&game_id) {
                            let slot = match kind {
                                ImageKind::Cover => &mut g.cover,
                                ImageKind::Icon => &mut g.icon,
                            };
                            old = slot.replace(path.clone());
                        }
                        if let Some(o) = old.filter(|o| *o != path) {
                            if o.starts_with(self.paths.covers())
                                || o.starts_with(self.paths.icons())
                            {
                                let _ = fs::remove_file(o);
                            }
                        }
                        self.save_library();
                        if self.screen == Screen::Covers {
                            self.covers = None;
                            self.screen = Screen::Details;
                        }
                        self.toast(
                            match kind {
                                ImageKind::Cover => "Cover updated",
                                ImageKind::Icon => "Icon updated",
                            },
                            false,
                        );
                    }
                    Err(e) => self.toast(format!("Download failed: {}", e), true),
                }
            }
        }
    }

    /// Housekeeping run once per frame.
    pub fn tick(&mut self) {
        if self.osk.is_some() && !matches!(self.modal, Some(Modal::TextEdit { .. })) {
            self.osk = None;
        }
        self.reload_library_if_changed();
        if let Some((_, t, err)) = &self.toast {
            let ttl = if *err { 8 } else { 4 };
            if t.elapsed() > Duration::from_secs(ttl) {
                self.toast = None;
            }
        }
        self.jobs.retain(|j| {
            j.lock()
                .map(|g| {
                    g.ended
                        .map(|e| e.elapsed() < Duration::from_secs(8))
                        .unwrap_or(true)
                })
                .unwrap_or(false)
        });
        if self.screen == Screen::Covers {
            self.request_thumb();
        }
        let now = Instant::now();
        let dt = now.duration_since(self.ig_last).as_secs_f32().min(0.1);
        self.ig_last = now;
        if self.screen == Screen::Controls && self.ctl_tab == 1 {
            if self.ig_preview.profile != self.ig_profile {
                self.ig_preview = Mapper::new(self.ig_profile.clone());
            }
            let f = self.ig_preview.update(&self.pad_state, dt);
            if dt > 0.0 {
                let k = 0.15;
                self.ig_mouse_rate.0 = self.ig_mouse_rate.0 * (1.0 - k) + f.rel.0 as f32 / dt * k;
                self.ig_mouse_rate.1 = self.ig_mouse_rate.1 * (1.0 - k) + f.rel.1 as f32 / dt * k;
            }
            if f.wheel != 0 {
                self.ig_wheel_at = Some((f.wheel, now));
            }
            self.ig_frame = f;
        }
        if self
            .capture
            .map(|c| c.started.elapsed() > Duration::from_secs(CAPTURE_SECS))
            .unwrap_or(false)
        {
            self.capture = None;
            self.toast("No input detected — binding unchanged", false);
        }
        if matches!(
            self.screen,
            Screen::Details | Screen::GameOpts | Screen::Mods | Screen::GameSaves
        ) && self.detail_game().is_none()
        {
            self.screen = Screen::Library;
        }
        let len = self.visible().len();
        if self.sel >= len {
            self.sel = len.saturating_sub(1);
        }
    }

    pub fn display_style(&self) -> DisplayStyle {
        self.settings.display_style
    }

    pub fn image_mode(&self) -> ImageMode {
        self.settings.image_mode
    }
}

impl App {
    // ------------------------------------------------------------ raw input → commands

    /// Keyboard input. Typing contexts get text; otherwise keys go through the mapping.
    pub fn on_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if ctrl && k.code == KeyCode::Char('k') {
            let target = self
                .installing_id
                .clone()
                .or_else(|| self.busy.keys().next().cloned())
                .or_else(|| {
                    // a tool in a prefix (winecfg, winetricks…), the open game's first
                    let here = self.tool_runs.contains_key(&self.detail_id);
                    here.then(|| self.detail_id.clone())
                        .or_else(|| self.tool_runs.keys().next().cloned())
                });
            match target {
                Some(id) => self.stop_run(&id),
                None => self.toast("No installer or tool is running", false),
            }
            return;
        }
        let name = controls::key_name(&k);
        if let Some(n) = &name {
            self.last_key = Some((n.clone(), Instant::now()));
        }
        if let Some(cap) = self.capture {
            if k.code == KeyCode::Esc {
                self.capture = None;
                self.toast("Binding cancelled", false);
            } else if cap.col < KEY_SLOTS {
                if let Some(n) = name {
                    self.capture = None;
                    let b = Bind::ALL[cap.row];
                    let moved = self.controls.set_key(b, cap.col, Some(n.clone()));
                    self.after_bind(b, &controls::key_label(&n), moved);
                }
            }
            return;
        }
        let fixed = || -> Option<Action> {
            Some(match k.code {
                KeyCode::Up => Action::Up,
                KeyCode::Down => Action::Down,
                KeyCode::Left => Action::Left,
                KeyCode::Right => Action::Right,
                KeyCode::Enter => Action::Select,
                KeyCode::Esc => Action::Back,
                KeyCode::Backspace => Action::Backspace,
                KeyCode::Delete => Action::Delete,
                KeyCode::Tab => Action::Tab,
                KeyCode::BackTab => Action::BackTab,
                KeyCode::PageUp => Action::PageUp,
                KeyCode::PageDown => Action::PageDown,
                KeyCode::Home => Action::Home,
                KeyCode::End => Action::End,
                _ => return None,
            })
        };
        if self.wants_text() {
            let a = match k.code {
                KeyCode::Char('u') if ctrl => Some(Action::ClearLine),
                KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => {
                    Some(Action::Char(c))
                }
                KeyCode::F(_) => name
                    .as_deref()
                    .and_then(|n| self.controls.lookup_key(n))
                    .map(|b| b.action()),
                _ => fixed(),
            };
            if let Some(a) = a {
                self.dispatch(a);
            }
            return;
        }
        // The controls screen always answers to the basic keys, so a bad mapping can be undone.
        if self.screen == Screen::Controls && self.modal.is_none() {
            if let Some(a) = fixed() {
                return self.dispatch(a);
            }
        }
        if let Some(b) = name.as_deref().and_then(|n| self.controls.lookup_key(n)) {
            return self.dispatch(b.action());
        }
        if let Some(a) = fixed() {
            self.dispatch(a);
        } else if let KeyCode::Char(c) = k.code {
            self.dispatch(Action::Char(c));
        }
    }

    /// Controller input from SDL.
    pub fn on_pad(&mut self, sig: PadSignal) {
        if !sig.repeat {
            self.last_pad = Some((sig.input, Instant::now()));
        }
        // While a game is played the controller is the game's (Guide opens the in-game menu
        // when that's switched on); the launcher's menus don't move behind it.
        if self.playing().is_some() && self.capture.is_none() {
            self.guide_pad(sig.input, sig.repeat);
            return;
        }
        if let Some(cap) = self.capture {
            if cap.col >= KEY_SLOTS && !sig.repeat {
                self.capture = None;
                let b = Bind::ALL[cap.row];
                let moved = self
                    .controls
                    .set_pad(b, cap.col - KEY_SLOTS, Some(sig.input));
                self.after_bind(b, sig.input.label(), moved);
            }
            return;
        }
        if !matches!(self.modal, Some(Modal::TextEdit { .. })) {
            self.osk = None;
        } else if self.osk_pad(sig.input, sig.repeat) {
            return;
        }
        let Some(b) = self.controls.lookup_pad(sig.input) else {
            return;
        };
        if sig.repeat && !b.repeats() {
            return;
        }
        self.dispatch(b.action());
    }

    fn right_click(&mut self, x: u16, y: u16) {
        self.capture = None;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
            .map(|(_, h)| *h);
        match hit {
            Some(Hit::CtlCell(r, c)) if self.modal.is_none() => {
                self.ctl_focus = CtlFocus::Table(r, c);
                self.clear_cell(r, c);
            }
            Some(Hit::CtlTune(i)) if self.modal.is_none() => {
                self.ctl_focus = CtlFocus::Tune(i);
                self.adjust_tuning(i, false);
            }
            Some(Hit::IgCell(r, c)) if self.modal.is_none() => {
                self.ig_focus = IgFocus::Row(r, c);
                self.ingame_action(Action::Delete);
            }
            _ => self.dispatch(Action::Back),
        }
    }

    // ------------------------------------------------------------ controls screen

    pub fn open_controls(&mut self) {
        if self.screen != Screen::Controls {
            self.ctl_return = self.screen;
            self.ctl_tab = 0;
        }
        self.screen = Screen::Controls;
        self.capture = None;
        self.ctl_focus = CtlFocus::Table(0, 0);
    }

    fn save_controls(&mut self) {
        if let Err(e) = self.controls.save(&self.paths) {
            self.toast(format!("Could not save controls: {}", e), true);
        }
    }

    fn after_bind(&mut self, b: Bind, what: &str, moved: Option<Bind>) {
        self.save_controls();
        match moved {
            Some(o) => self.toast(
                format!("{} → {} (removed from {})", what, b.label(), o.label()),
                false,
            ),
            None => self.toast(format!("{} → {}", what, b.label()), false),
        }
    }

    fn start_capture(&mut self, row: usize, col: usize) {
        if col >= KEY_SLOTS && self.pad_status.count == 0 {
            self.toast(
                "No controller connected — plug one in (or turn on Controller in Options)",
                true,
            );
            return;
        }
        self.capture = Some(Capture {
            row,
            col,
            started: Instant::now(),
        });
    }

    fn clear_cell(&mut self, row: usize, col: usize) {
        let b = Bind::ALL[row];
        if col < KEY_SLOTS {
            self.controls.set_key(b, col, None);
        } else {
            self.controls.set_pad(b, col - KEY_SLOTS, None);
        }
        self.save_controls();
    }

    fn load_preset(&mut self, name: &str) {
        match controls::load_preset(&self.paths, name) {
            Ok(c) => {
                let restart = c.tuning.steam_hidapi != self.controls.tuning.steam_hidapi;
                self.controls = c;
                self.controller_restart |= restart;
                self.save_controls();
                self.toast(format!("Loaded preset \"{}\"", name), false);
            }
            Err(e) => self.toast(format!("Could not load preset: {}", e), true),
        }
    }

    pub fn tuning_rows(&self) -> Vec<(&'static str, String)> {
        let t = &self.controls.tuning;
        let on = |b: bool| {
            if b {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        };
        vec![
            ("Stick deadzone", format!("{}%", t.stick_deadzone)),
            ("Trigger threshold", format!("{}%", t.trigger_threshold)),
            ("Repeat delay", format!("{} ms", t.repeat_delay_ms)),
            ("Repeat rate", format!("{} ms", t.repeat_rate_ms)),
            (
                "Touchpad click",
                if t.touch_split {
                    "Split L / R".into()
                } else {
                    "Whole pad".into()
                },
            ),
            (
                "Touch swipes",
                if t.touch_scroll {
                    "Scroll (drag)".into()
                } else {
                    "Flick (release)".into()
                },
            ),
            ("Swipe distance", format!("{}%", t.swipe_distance)),
            ("Touch taps", on(t.touch_taps)),
            (
                "Steam Ctrl / Deck",
                if t.steam_hidapi {
                    "SDL direct".into()
                } else {
                    "Other apps".into()
                },
            ),
        ]
    }

    pub fn adjust_tuning(&mut self, i: usize, up: bool) {
        let t = &mut self.controls.tuning;
        let step = |v: i32, d: i32, lo: i32, hi: i32| (v + if up { d } else { -d }).clamp(lo, hi);
        match i {
            0 => t.stick_deadzone = step(t.stick_deadzone as i32, 5, 10, 90) as u8,
            1 => t.trigger_threshold = step(t.trigger_threshold as i32, 5, 10, 90) as u8,
            2 => t.repeat_delay_ms = step(t.repeat_delay_ms as i32, 20, 100, 1000) as u16,
            3 => t.repeat_rate_ms = step(t.repeat_rate_ms as i32, 10, 30, 400) as u16,
            4 => t.touch_split = !t.touch_split,
            5 => t.touch_scroll = !t.touch_scroll,
            6 => t.swipe_distance = step(t.swipe_distance as i32, 5, 5, 80) as u8,
            7 => t.touch_taps = !t.touch_taps,
            8 => {
                t.steam_hidapi = !t.steam_hidapi;
                self.controller_restart = true;
            }
            _ => return,
        }
        self.controls.modified = true;
        self.save_controls();
    }

    // ------------------------------------------------------------ in-game controls tab

    pub fn set_ctl_tab(&mut self, tab: usize) {
        self.capture = None;
        if tab == 1 && self.ctl_tab != 1 {
            let target = self.ig_target.clone();
            self.ctl_tab = 1;
            self.load_ig(target);
        }
        self.ctl_tab = tab.min(1);
    }

    fn load_ig(&mut self, target: Option<String>) {
        self.ig_profile = match &target {
            Some(id) => mapper::effective(&self.paths, id),
            None => mapper::load_default(&self.paths),
        };
        self.ig_target = target.filter(|id| self.library.get(id).is_some());
        self.ig_preview = Mapper::new(self.ig_profile.clone());
    }

    /// Open Options › Controls on the In-game tab, editing `target` (None = global default).
    pub fn open_ingame(&mut self, target: Option<String>) {
        self.open_controls();
        self.ctl_tab = 1;
        self.load_ig(target);
        self.ig_focus = IgFocus::Row(0, 0);
    }

    pub fn ig_target_name(&self) -> String {
        match &self.ig_target {
            None => "Global default".into(),
            Some(id) => self
                .library
                .get(id)
                .map(|g| g.name.clone())
                .unwrap_or_else(|| "?".into()),
        }
    }

    /// True when the game being edited has its own profile (not the global default).
    pub fn ig_is_custom(&self) -> bool {
        self.ig_target
            .as_deref()
            .map(|id| mapper::has_custom(&self.paths, id))
            .unwrap_or(true)
    }

    fn ig_save(&mut self) {
        if let Err(e) = mapper::save(&self.paths, self.ig_target.as_deref(), &self.ig_profile) {
            self.toast(format!("Could not save profile: {}", e), true);
        }
    }

    pub fn ig_bar_labels(&self) -> Vec<String> {
        let p = &self.ig_profile;
        vec![
            format!("Profile: {} ▾", self.ig_target_name()),
            "Template ▾".into(),
            if self.ig_target.is_some() {
                "Use global default".into()
            } else {
                "Reset".into()
            },
            format!(
                "Remapping (all games): {}",
                if self.settings.ingame_remap {
                    "On"
                } else {
                    "Off"
                }
            ),
            format!(
                "This profile: {}",
                if p.enabled { "Enabled" } else { "Disabled" }
            ),
            format!(
                "Virtual pad: {}",
                if p.virtual_pad {
                    "Xbox 360"
                } else {
                    "Off (kb/mouse only)"
                }
            ),
        ]
    }

    pub fn ig_rows(&self) -> Vec<IgRow> {
        let p = &self.ig_profile;
        let mut v = Vec::new();
        match self.ig_section {
            0 => {
                v.push(IgRow::ShiftButton);
                v.extend(mapper::PHYS_BUTTONS.iter().map(|b| IgRow::Button(*b)));
            }
            1 => {
                for (s, st) in p.sticks.iter().enumerate() {
                    v.extend([IgRow::StickMode(s)]);
                    if st.mode != mapper::StickMode::Off {
                        v.extend([
                            IgRow::StickDz(s),
                            IgRow::StickSens(s),
                            IgRow::StickCurve(s),
                            IgRow::StickInvert(s),
                        ]);
                    }
                    if st.mode == mapper::StickMode::Buttons {
                        v.extend((0..4).map(|d| IgRow::StickDir(s, d)));
                    }
                }
                for (s, tr) in p.triggers.iter().enumerate() {
                    v.push(IgRow::TrigMode(s));
                    if tr.mode == mapper::TriggerMode::Buttons {
                        v.extend([IgRow::TrigThr(s), IgRow::TrigSoft(s), IgRow::TrigFull(s)]);
                    }
                }
            }
            2 => {
                for (t, tp) in p.touch.iter().enumerate() {
                    v.push(IgRow::TouchMode(t));
                    if tp.mode != mapper::TouchMode::Off {
                        v.push(IgRow::TouchSens(t));
                    }
                    if tp.mode == mapper::TouchMode::Buttons {
                        v.extend((0..4).map(|d| IgRow::TouchDir(t, d)));
                    }
                }
            }
            _ => {
                v.push(IgRow::GyroAct);
                if p.gyro.act != mapper::GyroAct::Off {
                    if p.gyro.act.needs_button() {
                        v.push(IgRow::GyroButton);
                    }
                    v.extend([
                        IgRow::GyroOut,
                        IgRow::GyroSensX,
                        IgRow::GyroSensY,
                        IgRow::GyroAxis,
                        IgRow::GyroInvX,
                        IgRow::GyroInvY,
                        IgRow::GyroDz,
                    ]);
                }
            }
        }
        v
    }

    /// (label, value) of a row; value is a binding label for binding rows.
    pub fn ig_row_text(&self, r: IgRow) -> (String, String) {
        let p = &self.ig_profile;
        let side = |s: usize| if s == 0 { "Left" } else { "Right" };
        let pad = |t: usize| {
            if t == 0 {
                "Left / only pad"
            } else {
                "Right pad"
            }
        };
        let yn = |b: bool| {
            if b {
                "Yes".to_string()
            } else {
                "No".to_string()
            }
        };
        match r {
            IgRow::ShiftButton => (
                "Shift-layer button".into(),
                mapper::activator_label(p.shift_button),
            ),
            IgRow::Button(b) => (b.label().into(), binding_of(p, BindRef::Button(b)).label()),
            IgRow::StickMode(s) => (
                format!("{} stick", side(s)),
                p.sticks[s].mode.label().into(),
            ),
            IgRow::StickDz(s) => ("  Deadzone".into(), format!("{}%", p.sticks[s].deadzone)),
            IgRow::StickSens(s) => (
                "  Sensitivity".into(),
                format!("{}%", p.sticks[s].sensitivity),
            ),
            IgRow::StickCurve(s) => ("  Response curve".into(), p.sticks[s].curve.label().into()),
            IgRow::StickInvert(s) => ("  Invert Y".into(), yn(p.sticks[s].invert_y)),
            IgRow::StickDir(s, d) => (format!("  {}", DIRS[d]), p.sticks[s].dirs[d].label()),
            IgRow::TrigMode(s) => (
                format!("{} trigger", side(s)),
                p.triggers[s].mode.label().into(),
            ),
            IgRow::TrigThr(s) => (
                "  Soft-pull point".into(),
                format!("{}%", p.triggers[s].threshold),
            ),
            IgRow::TrigSoft(s) => ("  Soft pull".into(), p.triggers[s].soft.label()),
            IgRow::TrigFull(s) => ("  Full pull".into(), p.triggers[s].full.label()),
            IgRow::TouchMode(t) => (pad(t).into(), p.touch[t].mode.label().into()),
            IgRow::TouchSens(t) => (
                "  Sensitivity".into(),
                format!("{}%", p.touch[t].sensitivity),
            ),
            IgRow::TouchDir(t, d) => (format!("  {}", DIRS[d]), p.touch[t].dirs[d].label()),
            IgRow::GyroAct => ("Gyro".into(), p.gyro.act.label().into()),
            IgRow::GyroButton => (
                "  Activation button".into(),
                mapper::activator_label(p.gyro.button),
            ),
            IgRow::GyroOut => (
                "  Output".into(),
                match p.gyro.out {
                    mapper::GyroOut::Mouse => "Mouse".into(),
                    mapper::GyroOut::RightStick => "Right stick".into(),
                },
            ),
            IgRow::GyroSensX => ("  Horizontal speed".into(), format!("{}%", p.gyro.sens_x)),
            IgRow::GyroSensY => ("  Vertical speed".into(), format!("{}%", p.gyro.sens_y)),
            IgRow::GyroAxis => (
                "  Horizontal from".into(),
                match p.gyro.axis {
                    mapper::GyroAxis::Yaw => "Yaw (turn)".into(),
                    mapper::GyroAxis::Roll => "Roll (tilt)".into(),
                },
            ),
            IgRow::GyroInvX => ("  Invert horizontal".into(), yn(p.gyro.invert_x)),
            IgRow::GyroInvY => ("  Invert vertical".into(), yn(p.gyro.invert_y)),
            IgRow::GyroDz => ("  Deadzone".into(), format!("{}°/s", p.gyro.deadzone)),
        }
    }

    pub fn ig_adjust(&mut self, r: IgRow, fwd: bool) {
        use mapper::*;
        let step = |v: i32, d: i32, lo: i32, hi: i32| (v + if fwd { d } else { -d }).clamp(lo, hi);
        let p = &mut self.ig_profile;
        match r {
            IgRow::ShiftButton => p.shift_button = cycle(&activator_choices(), p.shift_button, fwd),
            IgRow::StickMode(s) => p.sticks[s].mode = cycle(&StickMode::ALL, p.sticks[s].mode, fwd),
            IgRow::StickDz(s) => {
                p.sticks[s].deadzone = step(p.sticks[s].deadzone as i32, 5, 0, 60) as u8
            }
            IgRow::StickSens(s) => {
                p.sticks[s].sensitivity = step(p.sticks[s].sensitivity as i32, 10, 10, 500) as u16
            }
            IgRow::StickCurve(s) => p.sticks[s].curve = cycle(&Curve::ALL, p.sticks[s].curve, fwd),
            IgRow::StickInvert(s) => p.sticks[s].invert_y = !p.sticks[s].invert_y,
            IgRow::TrigMode(s) => {
                p.triggers[s].mode = cycle(&TriggerMode::ALL, p.triggers[s].mode, fwd)
            }
            IgRow::TrigThr(s) => {
                p.triggers[s].threshold = step(p.triggers[s].threshold as i32, 5, 5, 90) as u8
            }
            IgRow::TouchMode(t) => p.touch[t].mode = cycle(&TouchMode::ALL, p.touch[t].mode, fwd),
            IgRow::TouchSens(t) => {
                p.touch[t].sensitivity = step(p.touch[t].sensitivity as i32, 10, 10, 500) as u16
            }
            IgRow::GyroAct => p.gyro.act = cycle(&GyroAct::ALL, p.gyro.act, fwd),
            IgRow::GyroButton => p.gyro.button = cycle(&activator_choices(), p.gyro.button, fwd),
            IgRow::GyroOut => {
                p.gyro.out = if p.gyro.out == GyroOut::Mouse {
                    GyroOut::RightStick
                } else {
                    GyroOut::Mouse
                }
            }
            IgRow::GyroSensX => p.gyro.sens_x = step(p.gyro.sens_x as i32, 10, 10, 1000) as u16,
            IgRow::GyroSensY => p.gyro.sens_y = step(p.gyro.sens_y as i32, 10, 10, 1000) as u16,
            IgRow::GyroAxis => {
                p.gyro.axis = if p.gyro.axis == GyroAxis::Yaw {
                    GyroAxis::Roll
                } else {
                    GyroAxis::Yaw
                }
            }
            IgRow::GyroInvX => p.gyro.invert_x = !p.gyro.invert_x,
            IgRow::GyroInvY => p.gyro.invert_y = !p.gyro.invert_y,
            IgRow::GyroDz => p.gyro.deadzone = step(p.gyro.deadzone as i32, 1, 0, 20) as u8,
            IgRow::Button(_)
            | IgRow::StickDir(..)
            | IgRow::TrigSoft(_)
            | IgRow::TrigFull(_)
            | IgRow::TouchDir(..) => return,
        }
        self.ig_save();
    }

    fn open_out_pick(&mut self, target: BindRef) {
        let current = binding_of(&self.ig_profile, target);
        let items = out_items("");
        let sel = current
            .outs
            .first()
            .and_then(|o| items.iter().position(|(x, _)| x.as_ref() == Some(o)))
            .unwrap_or(0);
        let checked = if current.outs.len() > 1 {
            current.outs.clone()
        } else {
            Vec::new()
        };
        self.modal = Some(Modal::OutPick {
            target,
            filter: String::new(),
            sel,
            checked,
        });
    }

    fn ingame_action(&mut self, a: Action) {
        let rows = self.ig_rows();
        let n = rows.len().max(1);
        let f = self.ig_focus;
        match a {
            Action::Back | Action::Quit => return self.go_back(),
            Action::Options => return self.go_back(),
            Action::Tab | Action::BackTab => {
                self.ig_focus = match (f, a == Action::Tab) {
                    (IgFocus::Bar(_), true) | (IgFocus::Row(..), false) => {
                        IgFocus::Sections(self.ig_section)
                    }
                    (IgFocus::Sections(_), true) => IgFocus::Row(0, 0),
                    (IgFocus::Sections(_), false) => IgFocus::Bar(0),
                    (IgFocus::Row(..), true) => IgFocus::Bar(0),
                    (IgFocus::Bar(_), false) => IgFocus::Row(0, 0),
                };
                return;
            }
            _ => {}
        }
        match f {
            IgFocus::Bar(i) => match a {
                Action::Left => self.ig_focus = IgFocus::Bar(i.saturating_sub(1)),
                Action::Right => self.ig_focus = IgFocus::Bar((i + 1).min(IG_BAR_LEN - 1)),
                Action::Down => self.ig_focus = IgFocus::Sections(self.ig_section),
                Action::Select => match i {
                    0 => {
                        let mut entries = vec![(None, "Global default".to_string(), true)];
                        for g in &self.library.games {
                            entries.push((
                                Some(g.id.clone()),
                                g.name.clone(),
                                mapper::has_custom(&self.paths, &g.id),
                            ));
                        }
                        let sel = entries
                            .iter()
                            .position(|e| e.0 == self.ig_target)
                            .unwrap_or(0);
                        self.modal = Some(Modal::ProfilePick { entries, sel });
                    }
                    1 => self.modal = Some(Modal::TemplatePick { sel: 0 }),
                    2 => match self.ig_target.clone() {
                        Some(id) => {
                            let _ = mapper::delete(&self.paths, &id);
                            self.load_ig(Some(id));
                            self.toast("This game now uses the global default profile", false);
                        }
                        None => {
                            self.ig_profile = GameProfile::default();
                            self.ig_save();
                            self.toast("Global default reset to the Gamepad template", false);
                        }
                    },
                    3 => {
                        self.settings.ingame_remap = !self.settings.ingame_remap;
                        self.save_settings();
                    }
                    4 => {
                        self.ig_profile.enabled = !self.ig_profile.enabled;
                        self.ig_save();
                    }
                    _ => {
                        self.ig_profile.virtual_pad = !self.ig_profile.virtual_pad;
                        self.ig_save();
                    }
                },
                _ => {}
            },
            IgFocus::Sections(i) => match a {
                Action::Left => {
                    self.ig_section = i.saturating_sub(1);
                    self.ig_focus = IgFocus::Sections(self.ig_section);
                }
                Action::Right => {
                    self.ig_section = (i + 1).min(IG_SECTIONS.len() - 1);
                    self.ig_focus = IgFocus::Sections(self.ig_section);
                }
                Action::Up => self.ig_focus = IgFocus::Bar(0),
                Action::Down | Action::Select => self.ig_focus = IgFocus::Row(0, 0),
                _ => {}
            },
            IgFocus::Row(r, c) => {
                let r = r.min(n - 1);
                let row = rows.get(r).copied();
                let cols = if self.ig_section == 0 && row != Some(IgRow::ShiftButton) {
                    3
                } else {
                    1
                };
                let c = c.min(cols - 1);
                match a {
                    Action::Up => {
                        self.ig_focus = if r == 0 {
                            IgFocus::Sections(self.ig_section)
                        } else {
                            IgFocus::Row(r - 1, c)
                        }
                    }
                    Action::Down => self.ig_focus = IgFocus::Row((r + 1).min(n - 1), c),
                    Action::PageUp => self.ig_focus = IgFocus::Row(r.saturating_sub(8), c),
                    Action::PageDown => self.ig_focus = IgFocus::Row((r + 8).min(n - 1), c),
                    Action::Home => self.ig_focus = IgFocus::Row(0, c),
                    Action::End => self.ig_focus = IgFocus::Row(n - 1, c),
                    Action::Left | Action::Right => {
                        let fwd = a == Action::Right;
                        match row {
                            Some(IgRow::Button(_)) => {
                                self.ig_focus = IgFocus::Row(
                                    r,
                                    if fwd {
                                        (c + 1).min(2)
                                    } else {
                                        c.saturating_sub(1)
                                    },
                                )
                            }
                            Some(rw) if rw.bind().is_none() => self.ig_adjust(rw, fwd),
                            _ => {}
                        }
                    }
                    Action::Select => match row {
                        Some(IgRow::Button(b)) => match c {
                            0 => self.open_out_pick(BindRef::Button(b)),
                            1 => self.open_out_pick(BindRef::Shift(b)),
                            _ => {
                                let bm = binding_mut(&mut self.ig_profile, BindRef::Button(b));
                                bm.mode = bm.mode.next();
                                self.ig_save();
                            }
                        },
                        Some(rw) => match rw.bind() {
                            Some(t) => self.open_out_pick(t),
                            None => self.ig_adjust(rw, true),
                        },
                        None => {}
                    },
                    Action::Delete | Action::Edit | Action::Backspace => {
                        let target = match (row, c) {
                            (Some(IgRow::Button(b)), 1) => Some(BindRef::Shift(b)),
                            (Some(rw), _) => rw.bind(),
                            _ => None,
                        };
                        if let Some(t) = target {
                            *binding_mut(&mut self.ig_profile, t) = Binding::default();
                            self.ig_save();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn controls_action(&mut self, a: Action) {
        if self.capture.is_some() {
            return;
        }
        match a {
            Action::NextTab | Action::PrevTab => return self.set_ctl_tab(1 - self.ctl_tab),
            _ if self.ctl_tab == 1 => return self.ingame_action(a),
            _ => {}
        }
        let rows = Bind::ALL.len();
        let f = self.ctl_focus;
        let next_zone = |f: CtlFocus, fwd: bool| match (f, fwd) {
            (CtlFocus::Bar(_), true) => CtlFocus::Table(0, 0),
            (CtlFocus::Table(..), true) => CtlFocus::Tune(0),
            (CtlFocus::Tune(_), true) => CtlFocus::Bar(0),
            (CtlFocus::Bar(_), false) => CtlFocus::Tune(0),
            (CtlFocus::Table(..), false) => CtlFocus::Bar(0),
            (CtlFocus::Tune(_), false) => CtlFocus::Table(0, 0),
        };
        match a {
            Action::Back | Action::Quit => return self.go_back(),
            Action::Tab => return self.ctl_focus = next_zone(f, true),
            Action::BackTab => return self.ctl_focus = next_zone(f, false),
            Action::Options => {
                self.go_back();
                return;
            }
            _ => {}
        }
        match f {
            CtlFocus::Bar(i) => match a {
                Action::Left => self.ctl_focus = CtlFocus::Bar(i.saturating_sub(1)),
                Action::Right => self.ctl_focus = CtlFocus::Bar((i + 1).min(CTL_BAR.len() - 1)),
                Action::Down => self.ctl_focus = CtlFocus::Table(0, 0),
                Action::Select => match i {
                    0 => {
                        let entries = controls::list_presets(&self.paths);
                        let sel = entries
                            .iter()
                            .position(|e| e.name == self.controls.preset)
                            .unwrap_or(0);
                        self.modal = Some(Modal::PresetPick { entries, sel });
                    }
                    1 => {
                        let suggestion =
                            if controls::BUILTIN.contains(&self.controls.preset.as_str()) {
                                String::new()
                            } else {
                                self.controls.preset.clone()
                            };
                        self.modal = Some(Modal::TextEdit {
                            title: "Save controls as preset".into(),
                            value: suggestion,
                            target: TextTarget::PresetName,
                            secret: false,
                        });
                    }
                    2 => {
                        let name = self.controls.preset.clone();
                        if controls::BUILTIN.contains(&name.as_str()) {
                            self.toast("Built-in presets can't be deleted", false);
                        } else {
                            self.modal = Some(Modal::Confirm {
                                kind: ConfirmKind::DeletePreset(name),
                                sel: 1,
                            });
                        }
                    }
                    _ => {
                        let name = self.controls.preset.clone();
                        if controls::load_preset(&self.paths, &name).is_ok() {
                            self.load_preset(&name);
                        } else {
                            self.load_preset("Default");
                        }
                    }
                },
                _ => {}
            },
            CtlFocus::Table(r, c) => match a {
                Action::Up => {
                    self.ctl_focus = if r == 0 {
                        CtlFocus::Bar(0)
                    } else {
                        CtlFocus::Table(r - 1, c)
                    }
                }
                Action::Down => self.ctl_focus = CtlFocus::Table((r + 1).min(rows - 1), c),
                Action::Left => self.ctl_focus = CtlFocus::Table(r, c.saturating_sub(1)),
                Action::Right => {
                    self.ctl_focus = if c + 1 >= CTL_COLS {
                        CtlFocus::Tune(0)
                    } else {
                        CtlFocus::Table(r, c + 1)
                    }
                }
                Action::PageUp => self.ctl_focus = CtlFocus::Table(r.saturating_sub(8), c),
                Action::PageDown => self.ctl_focus = CtlFocus::Table((r + 8).min(rows - 1), c),
                Action::Home => self.ctl_focus = CtlFocus::Table(0, c),
                Action::End => self.ctl_focus = CtlFocus::Table(rows - 1, c),
                Action::Select => self.start_capture(r, c),
                Action::Delete | Action::Edit | Action::Backspace => self.clear_cell(r, c),
                _ => {}
            },
            CtlFocus::Tune(i) => match a {
                Action::Up => {
                    self.ctl_focus = if i == 0 {
                        CtlFocus::Bar(CTL_BAR.len() - 1)
                    } else {
                        CtlFocus::Tune(i - 1)
                    }
                }
                Action::Down => self.ctl_focus = CtlFocus::Tune((i + 1).min(TUNE_ROWS - 1)),
                Action::Left => self.adjust_tuning(i, false),
                Action::Right | Action::Select => self.adjust_tuning(i, true),
                _ => {}
            },
        }
    }
}

/// Start the mapper helper and wait for its status line.
/// Starts the mapper and waits for its status line. With `menu`, later lines (controller
/// inputs for the in-game menu) are passed on as `AppEvent::MenuPad`.
fn start_mapper(
    cmd: &mut std::process::Command,
    menu: Option<(String, Sender<AppEvent>)>,
) -> Result<(std::process::Child, String), String> {
    use std::io::BufRead;
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start the mapper: {}", e))?;
    let stdout = child.stdout.take().ok_or("mapper has no stdout")?;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut r = std::io::BufReader::new(stdout);
        let mut line = String::new();
        let _ = r.read_line(&mut line);
        let _ = tx.send(line);
        let Some((id, events)) = menu else {
            return;
        };
        for line in r.lines() {
            let Ok(line) = line else { break };
            if let Ok(m) = serde_json::from_str::<crate::mapperd::MenuInput>(line.trim()) {
                let sig = PadSignal {
                    input: m.input,
                    repeat: m.repeat,
                };
                if events.send(AppEvent::MenuPad(id.clone(), sig)).is_err() {
                    break;
                }
            }
        }
    });
    let fail = |child: &mut std::process::Child, msg: String| {
        let _ = child.kill();
        let _ = child.wait();
        Err(msg)
    };
    match rx.recv_timeout(Duration::from_secs(6)) {
        Ok(line) => match serde_json::from_str::<crate::mapperd::Status>(line.trim()) {
            Ok(st) if st.ok => Ok((child, st.message)),
            Ok(st) => fail(&mut child, st.message),
            Err(_) => fail(
                &mut child,
                "the mapper exited unexpectedly (see logs/mapper.log)".into(),
            ),
        },
        Err(_) => fail(&mut child, "the mapper did not respond".into()),
    }
}

/// "setup_cool-game_v1.2.exe" -> "Cool Game V1.2"
pub fn pretty_name(path: &Path) -> String {
    const JUNK: &[&str] = &[
        "setup",
        "installer",
        "install",
        "gog",
        "x64",
        "win64",
        "win32",
    ];
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let words: Vec<String> = stem
        .split(['_', '-', ' '])
        .filter(|w| !w.is_empty() && !JUNK.contains(&w.to_lowercase().as_str()))
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        if stem.is_empty() {
            "Untitled".into()
        } else {
            stem
        }
    } else {
        words.join(" ")
    }
}

/// Expand a leading `~` to the home directory.
pub fn shellexpand(s: &str) -> String {
    if let Some(rest) = s.strip_prefix('~') {
        if let Some(h) = dirs::home_dir() {
            return format!("{}{}", h.display(), rest);
        }
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that touch process-wide environment variables or run fake runners take this.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn test_app(tag: &str) -> App {
        let _env = env_lock();
        let root = std::env::temp_dir().join(format!("pk-app-{}-{}", tag, std::process::id()));
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::new(Paths::at(&root).unwrap(), tx);
        app.controls = Controls::default();
        app
    }

    /// A stand-in for SteamGridDB: knows one game, "Spyro the Dragon", with one 600×900 cover.
    fn fake_sgdb() -> String {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        let base = addr.clone();
        thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut line = String::new();
                let mut r = BufReader::new(c.try_clone().unwrap());
                r.read_line(&mut line).unwrap();
                let mut auth = String::new();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    if h.to_lowercase().starts_with("authorization:") {
                        auth = h.trim().to_string();
                    }
                }
                let path = line.split(' ').nth(1).unwrap_or("").to_string();
                let (status, body): (&str, Vec<u8>) = if path.starts_with("/img/") {
                    ("200 OK", b"PNGDATA".to_vec())
                } else if !auth.ends_with("good-key") {
                    ("401 Unauthorized", b"{}".to_vec())
                } else if path.starts_with("/search/autocomplete/Spyro") {
                    (
                        "200 OK",
                        br#"{"success":true,"data":[{"id":7,"name":"Spyro the Dragon"}]}"#.to_vec(),
                    )
                } else if path.starts_with("/search/") {
                    ("200 OK", br#"{"success":true,"data":[]}"#.to_vec())
                } else if path.starts_with("/grids/game/7") {
                    let b = format!(
                        r#"{{"success":true,"data":[{{"id":1,"url":"{0}/img/1.jpg","width":460,"height":215}},{{"id":2,"url":"{0}/img/2.png","width":600,"height":900}}]}}"#,
                        base
                    );
                    ("200 OK", b.into_bytes())
                } else {
                    ("404 Not Found", b"{}".to_vec())
                };
                let _ = write!(
                    c,
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status,
                    body.len()
                );
                let _ = c.write_all(&body);
            }
        });
        addr
    }

    #[test]
    fn library_changes_from_outside_are_picked_up() {
        let mut app = test_app("reload");
        app.library.games.push(Game {
            id: "r".into(),
            name: "R".into(),
            ..Default::default()
        });
        app.save_library();
        // Another play_killer (`run`) adds playtime.
        std::thread::sleep(Duration::from_millis(20));
        let mut other = Library::load(&app.paths).library;
        other.games[0].playtime_secs = 99;
        other.save(&app.paths).unwrap();
        app.tick();
        assert_eq!(app.library.games[0].playtime_secs, 0, "checked every 2 s");
        app.library_checked = Instant::now() - Duration::from_secs(3);
        app.tick();
        assert_eq!(app.library.games[0].playtime_secs, 99);
        // Read-only libraries aren't saved.
        app.library_read_only = true;
        app.library.games[0].playtime_secs = 1;
        app.save_library();
        assert_eq!(Library::load(&app.paths).library.games[0].playtime_secs, 99);
    }

    #[test]
    fn sorting_recent_and_hidden_games() {
        use crate::config::SortOrder;
        let mut app = test_app("sort");
        app.library.games.clear();
        let g = |id: &str, played: Option<u64>, secs: u64, added: u64| Game {
            id: id.into(),
            name: id.into(),
            last_played: played,
            playtime_secs: secs,
            added,
            ..Default::default()
        };
        app.library.games = vec![
            g("a", Some(10), 5, 3),
            g("b", None, 0, 2),
            g("c", Some(30), 1, 1),
            g("d", Some(20), 9, 4),
        ];
        let ids = |app: &App, s: &Shelf| -> Vec<String> {
            app.shelf_games(s)
                .into_iter()
                .map(|i| app.library.games[i].id.clone())
                .collect()
        };
        assert_eq!(ids(&app, &Shelf::All), ["a", "b", "c", "d"]);
        assert_eq!(app.shelves(), [Shelf::All, Shelf::Recent]);
        assert_eq!(ids(&app, &Shelf::Recent), ["c", "d", "a"]);
        app.settings.sort = SortOrder::Playtime;
        assert_eq!(ids(&app, &Shelf::All), ["d", "a", "c", "b"]);
        app.settings.sort = SortOrder::Added;
        assert_eq!(ids(&app, &Shelf::All), ["d", "a", "b", "c"]);
        assert_eq!(SortOrder::Added.step(true), SortOrder::Name);
        // Hidden: out of every list but its own.
        app.library.games[2].hidden = true;
        assert_eq!(ids(&app, &Shelf::All), ["d", "a", "b"]);
        assert_eq!(ids(&app, &Shelf::Recent), ["d", "a"]);
        assert_eq!(ids(&app, &Shelf::Hidden), ["c"]);
        assert_eq!(app.shelves(), [Shelf::All, Shelf::Recent, Shelf::Hidden]);
        // Without categories, "All games" still lists its games in the side menu.
        assert!(matches!(
            app.side_rows()[1],
            SideRow::Game {
                shelf: Shelf::All,
                ..
            }
        ));
    }

    #[test]
    fn on_screen_keyboard() {
        let mut app = test_app("osk");
        let press = |app: &mut App, input: PadInput| {
            app.on_pad(PadSignal {
                input,
                repeat: false,
            })
        };
        app.modal = Some(Modal::TextEdit {
            title: "Name".into(),
            value: String::new(),
            target: TextTarget::SgdbSearch,
            secret: false,
        });
        // The first press shows the keyboard on "q" and types it.
        press(&mut app, PadInput::A);
        assert!(app.osk.is_some());
        press(&mut app, PadInput::DPadRight);
        press(&mut app, PadInput::Y);
        press(&mut app, PadInput::A);
        press(&mut app, PadInput::X);
        let value = |app: &App| match &app.modal {
            Some(Modal::TextEdit { value, .. }) => value.clone(),
            _ => "<closed>".into(),
        };
        assert_eq!(value(&app), "qW ");
        press(&mut app, PadInput::B);
        assert_eq!(value(&app), "qW");
        // A held A doesn't repeat; a held B does.
        app.on_pad(PadSignal {
            input: PadInput::A,
            repeat: true,
        });
        assert_eq!(value(&app), "qW");
        // A keyboard key hides it.
        app.dispatch(Action::Char('z'));
        assert!(app.osk.is_none());
        assert_eq!(value(&app), "qWz");
        // B on an empty box cancels.
        app.modal = Some(Modal::TextEdit {
            title: "Name".into(),
            value: String::new(),
            target: TextTarget::SgdbSearch,
            secret: false,
        });
        press(&mut app, PadInput::DPadDown);
        press(&mut app, PadInput::B);
        assert!(app.modal.is_none());
        app.tick();
        assert!(app.osk.is_none());
    }

    #[test]
    fn automatic_covers() {
        let _env = env_lock();
        let root = std::env::temp_dir().join(format!("pk-app-covers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        std::env::set_var("PK_SGDB_TEST_URL", fake_sgdb());
        // The fake server is local: don't send requests through a proxy.
        let proxies: Vec<(&str, Option<std::ffi::OsString>)> = [
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
        .into_iter()
        .map(|k| (k, std::env::var_os(k)))
        .collect();
        for (k, _) in &proxies {
            std::env::remove_var(k);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::new(Paths::at(&root).unwrap(), tx);
        let add = |app: &mut App, name: &str| {
            let g = Game {
                id: library::new_id(),
                name: name.into(),
                ..Default::default()
            };
            let id = g.id.clone();
            app.library.games.push(g);
            id
        };
        let spyro = add(&mut app, "Spyro the Dragon");
        let other = add(&mut app, "Nothing Like It");
        let pump = |app: &mut App, rx: &std::sync::mpsc::Receiver<AppEvent>| {
            while app.cover_busy {
                let ev = rx.recv_timeout(Duration::from_secs(10)).expect("no reply");
                app.on_event(ev);
            }
        };

        // Off without SteamGridDB and a key.
        app.auto_covers(vec![spyro.clone()]);
        assert!(!app.cover_busy && app.cover_queue.is_empty());

        app.settings.steamgriddb = true;
        app.settings.steamgriddb_key = "good-key".into();
        app.auto_covers(vec![spyro.clone(), other.clone()]);
        pump(&mut app, &rx);
        let cover = app.library.get(&spyro).unwrap().cover.clone().unwrap();
        assert!(cover.ends_with(format!("{}-2.png", spyro)));
        assert_eq!(fs::read(&cover).unwrap(), b"PNGDATA");
        assert!(app.library.get(&other).unwrap().cover.is_none());

        // Turned off: new games aren't looked up; fetching missing covers still works.
        app.settings.auto_covers = false;
        let spyro2 = add(&mut app, "Spyro: the dragon");
        app.auto_covers(vec![spyro2.clone()]);
        assert!(!app.cover_busy);
        app.fetch_missing_covers();
        assert_eq!(app.cover_run, Some((0, 0, 2)));
        pump(&mut app, &rx);
        assert!(app.cover_run.is_none());
        assert!(app.library.get(&spyro2).unwrap().cover.is_some());
        assert!(app.toast.as_ref().unwrap().0.contains("1 of 2"));

        // A rejected key stops the queue and says why.
        app.settings.steamgriddb_key = "bad".into();
        let a = add(&mut app, "Spyro the Dragon");
        let b = add(&mut app, "Spyro the Dragon");
        app.settings.auto_covers = true;
        app.auto_covers(vec![a, b]);
        pump(&mut app, &rx);
        assert!(app.cover_queue.is_empty());
        assert!(app.toast.as_ref().unwrap().0.contains("rejected"));
        std::env::remove_var("PK_SGDB_TEST_URL");
        for (k, v) in proxies {
            if let Some(v) = v {
                std::env::set_var(k, v);
            }
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pad_capture_and_routing() {
        let mut app = test_app("pad");
        app.pad_status.count = 1;
        app.open_controls();
        // Quick play row, first controller column
        let row = Bind::ALL.iter().position(|b| *b == Bind::Play).unwrap();
        app.ctl_focus = CtlFocus::Table(row, KEY_SLOTS);
        app.dispatch(Action::Select);
        assert!(app.capture.is_some());
        app.on_pad(PadSignal {
            input: PadInput::Paddle1,
            repeat: false,
        });
        assert!(app.capture.is_none());
        assert_eq!(app.controls.lookup_pad(PadInput::Paddle1), Some(Bind::Play));
        // Start opens Options from the library; repeats don't fire one-shot commands
        app.go_back();
        app.modal = None;
        app.screen = Screen::Library;
        app.on_pad(PadSignal {
            input: PadInput::Start,
            repeat: true,
        });
        assert!(app.modal.is_none());
        app.on_pad(PadSignal {
            input: PadInput::Start,
            repeat: false,
        });
        assert!(matches!(app.modal, Some(Modal::Options)));
        // Swipe down moves down within options
        let before = app.options_sel;
        app.on_pad(PadSignal {
            input: PadInput::TouchSwipeDown,
            repeat: false,
        });
        assert_eq!(app.options_sel, before + 1);
    }

    #[test]
    fn keyboard_routing_respects_text_fields() {
        let mut app = test_app("key");
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        app.on_key(key('o'));
        assert!(matches!(app.modal, Some(Modal::Options)));
        app.modal = None;
        app.open_form(None);
        app.form.focus = F_NAME;
        app.on_key(key('q'));
        app.on_key(key('o'));
        assert_eq!(app.form.name, "qo");
        assert!(!app.quit && app.modal.is_none());
        // a rebound key is honoured outside text fields
        app.screen = Screen::Library;
        app.controls.set_key(Bind::Quit, 0, Some("z".into()));
        app.on_key(key('q'));
        assert!(!app.quit);
        app.on_key(key('z'));
        assert!(app.quit);
    }

    #[test]
    fn mapper_handshake() {
        let mut ok = std::process::Command::new("sh");
        ok.args([
            "-c",
            r#"echo '{"ok":true,"message":"remapping test"}'; sleep 5"#,
        ])
        .stdout(Stdio::piped());
        let (mut child, msg) = start_mapper(&mut ok, None).unwrap();
        assert_eq!(msg, "remapping test");
        child.kill().unwrap();
        let mut bad = std::process::Command::new("sh");
        bad.args(["-c", r#"echo '{"ok":false,"message":"no uinput"}'"#])
            .stdout(Stdio::piped());
        assert_eq!(start_mapper(&mut bad, None).unwrap_err(), "no uinput");
        let mut junk = std::process::Command::new("true");
        junk.stdout(Stdio::piped());
        assert!(start_mapper(&mut junk, None)
            .unwrap_err()
            .contains("exited unexpectedly"));
    }

    #[test]
    fn ingame_editor_and_profiles() {
        let mut app = test_app("ig");
        app.library.games.push(Game {
            id: "g1".into(),
            name: "Game One".into(),
            ..Default::default()
        });
        app.open_ingame(Some("g1".into()));
        assert_eq!(app.ctl_tab, 1);
        assert!(!app.ig_is_custom());
        // bind B to a key through the output picker (filter + Enter)
        let row = app
            .ig_rows()
            .iter()
            .position(|r| *r == IgRow::Button(PadInput::B))
            .unwrap();
        app.ig_focus = IgFocus::Row(row, 0);
        app.dispatch(Action::Select);
        assert!(matches!(app.modal, Some(Modal::OutPick { .. })));
        for c in "key f5".chars() {
            app.dispatch(Action::Char(c));
        }
        app.dispatch(Action::Select);
        assert_eq!(
            binding_of(&app.ig_profile, BindRef::Button(PadInput::B)).outs,
            vec![Out::Key("F5".into())]
        );
        assert!(app.ig_is_custom(), "editing a game creates its own profile");
        assert_eq!(
            mapper::effective(&app.paths, "g1").buttons[&PadInput::B].outs,
            vec![Out::Key("F5".into())]
        );
        // adjust gyro in the Gyro section
        app.ig_section = 3;
        app.ig_focus = IgFocus::Row(0, 0);
        app.dispatch(Action::Right);
        assert_eq!(app.ig_profile.gyro.act, mapper::GyroAct::Always);
        // tab switching with LB/RB
        app.dispatch(Action::PrevTab);
        assert_eq!(app.ctl_tab, 0);
        // back to global default
        app.set_ctl_tab(1);
        app.ig_focus = IgFocus::Bar(2);
        app.dispatch(Action::Select);
        assert!(!app.ig_is_custom());
        assert_eq!(virtual_ids(&[(0x045e, 0x028e)]), (0x045e, 0x02ea));
    }

    /// A fake GE-Proton whose steam.exe helper can't start programs (like the GPD report):
    /// `run` fails with err:steam:run_process, `runinprefix` works, `run wineboot -u` makes the prefix.
    #[test]
    fn proton_direct_launch_and_fallback() {
        use std::os::unix::fs::PermissionsExt;
        let mut app = test_app("proton");
        let _env = env_lock();
        let root = app.paths.data.join("fake-proton");
        fs::create_dir_all(root.join("files/bin")).unwrap();
        let calls = root.join("calls.txt");
        let script = format!(
            r#"#!/bin/sh
echo "$*" >> '{calls}'
case "$1 $2" in
  runinprefix*) exit 0;;
  "run wineboot") mkdir -p "$STEAM_COMPAT_DATA_PATH/pfx" && touch "$STEAM_COMPAT_DATA_PATH/pfx/system.reg"; exit 0;;
  run*) echo 'init: unable to load native steamclient library'
        echo '0024:err:steam:run_process Failed to create process L"Z:\\x\\setup.exe": 740'; exit 1;;
esac
exit 3
"#,
            calls = calls.display()
        );
        let proton = root.join("proton");
        fs::write(&proton, script).unwrap();
        fs::set_permissions(&proton, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("files/bin/wine"), "").unwrap();
        fs::set_permissions(
            root.join("files/bin/wine"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            std::env::set_var("DISPLAY", ":0");
        }
        let exe = app.paths.data.join("setup.exe");
        fs::write(&exe, b"MZ not really").unwrap();
        let game = Game {
            id: "pg".into(),
            name: "Proton Game".into(),
            exe: exe.clone(),
            runner: root.clone(),
            runner_kind: RunnerKind::Proton,
            prefix: app.paths.data.join("prefixes/pg"),
            ..Default::default()
        };
        app.library.games.push(game.clone());
        let run = |mut c: std::process::Command| c.status().unwrap().code();

        // Installer: Proton prefix made first, then started directly.
        let p = app
            .prepare_run(&game, &exe, "", true)
            .unwrap_or_else(|e| panic!("{:?}", e.iter().map(|p| &p.what).collect::<Vec<_>>()));
        assert!(p.direct);
        assert_eq!(run(p.init.expect("prefix init")), Some(0));
        assert!(runners::proton_prefix_ready(&game.prefix));
        assert_eq!(p.cmd.get_args().next().unwrap(), "runinprefix");
        assert_eq!(run(p.cmd), Some(0));
        let log = fs::read_to_string(&p.log).unwrap();
        assert!(log.contains("runinprefix") && log.contains("installers don't need"));

        // Game: normal `run` first; its failure is explained and remembered.
        let p = app.prepare_run(&game, &exe, "", false).unwrap();
        assert!(!p.direct && p.init.is_none());
        assert_eq!(p.cmd.get_args().next().unwrap(), "run");
        assert_eq!(run(p.cmd), Some(1));
        let logged = fs::read_to_string(&p.log).unwrap();
        let why = diagnose::explain(
            Some(1),
            &logged,
            RunnerKind::Proton,
            &game.prefix,
            Some(true),
        );
        assert!(
            why[0].what.contains("administrator rights"),
            "{:?}",
            why[0].what
        );
        app.run_info.insert(
            "pg".into(),
            RunInfo {
                log: p.log.clone(),
                warnings: vec![],
                kind: RunnerKind::Proton,
                prefix: game.prefix.clone(),
                ws: None,
                direct: false,
                run: Run::Game,
            },
        );
        app.on_event(AppEvent::GameExited {
            id: "pg".into(),
            secs: 1,
            code: Some(1),
        });
        assert_eq!(app.library.get_mut("pg").unwrap().proton_direct, Some(true));
        let saved = app.library.get_mut("pg").unwrap().clone();
        let p = app.prepare_run(&saved, &exe, "", false).unwrap();
        assert!(p.direct, "remembered for next time");
        assert_eq!(p.cmd.get_args().next().unwrap(), "runinprefix");
        let _ = fs::remove_dir_all(&app.paths.data);
    }

    /// The Proton options and Mods pages: variables, DLL overrides, mod-loader DLLs, launch
    /// options, and winecfg run as a tool (no playtime, own log).
    #[test]
    fn game_pages_settings_and_tools() {
        use crate::gamecfg::{GamePick, PageRow};
        use std::os::unix::fs::PermissionsExt;
        let mut app = test_app("pages");
        let _env = env_lock();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        let root = app.paths.data.join("fake-proton");
        fs::create_dir_all(root.join("files/bin")).unwrap();
        let calls = root.join("calls.txt");
        let script = format!(
            r#"#!/bin/sh
echo "$* | $WINEDLLOVERRIDES | $DXVK_HUD" >> '{calls}'
case "$1 $2" in
  "run wineboot") mkdir -p "$STEAM_COMPAT_DATA_PATH/pfx" && touch "$STEAM_COMPAT_DATA_PATH/pfx/system.reg";;
esac
exit 0
"#,
            calls = calls.display()
        );
        fs::write(root.join("proton"), script).unwrap();
        fs::write(root.join("files/bin/wine"), "").unwrap();
        for f in ["proton", "files/bin/wine"] {
            fs::set_permissions(root.join(f), fs::Permissions::from_mode(0o755)).unwrap();
        }
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            std::env::set_var("DISPLAY", ":0");
        }
        let dir = app.paths.data.join("games/modded");
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Game.exe");
        let loader = dir.join("loader.exe");
        for f in [&exe, &loader] {
            fs::write(f, b"MZ not really").unwrap();
        }
        fs::write(dir.join("dinput8.dll"), "").unwrap();
        app.library.games.push(Game {
            id: "m".into(),
            name: "Modded".into(),
            exe: exe.clone(),
            runner: root.clone(),
            runner_kind: RunnerKind::Proton,
            prefix: app.paths.data.join("prefixes/m"),
            ..Default::default()
        });
        app.detail_id = "m".into();
        app.screen = Screen::Details;
        let type_text = |app: &mut App, text: &str| {
            for c in text.chars() {
                app.dispatch(Action::Char(c));
            }
            app.dispatch(Action::Select);
        };
        let goto = |app: &mut App, row: PageRow| {
            app.page_sel = app.page_rows().iter().position(|r| *r == row).unwrap();
        };

        // Proton options: the button opens the page on its first selectable row.
        app.activate(Hit::GameOpts, false);
        assert_eq!(app.screen, Screen::GameOpts);
        let gamemode = PageRow::Tool(crate::tools::Tool::GameMode);
        assert_eq!(app.page_rows()[app.page_sel], gamemode);
        // Gamescope: on, its options row appears; a launch needs it installed.
        let gamescope = PageRow::Tool(crate::tools::Tool::Gamescope);
        goto(&mut app, gamescope.clone());
        app.dispatch(Action::Select);
        assert!(app.library.get("m").unwrap().tools.gamescope);
        goto(&mut app, PageRow::GamescopeArgs);
        app.dispatch(Action::Select);
        app.dispatch(Action::ClearLine);
        type_text(&mut app, "-W 1280 -H 800");
        assert_eq!(
            app.library.get("m").unwrap().tools.gamescope_args,
            "-W 1280 -H 800"
        );
        if runners::which("gamescope").is_none() {
            let g = app.library.get("m").unwrap().clone();
            let err = app.prepare_run(&g, &g.exe, "", false).err().unwrap();
            assert!(err.iter().any(|p| p.what.contains("Gamescope")));
            // Installers and tools don't go through it.
            assert!(app.prepare_run(&g, &g.exe, "", true).is_ok());
        }
        goto(&mut app, gamescope);
        app.dispatch(Action::Select);
        assert!(!app.page_rows().contains(&PageRow::GamescopeArgs));
        goto(&mut app, PageRow::AddEnv);
        app.dispatch(Action::Select);
        type_text(&mut app, "1BAD=x");
        assert!(
            matches!(app.modal, Some(Modal::TextEdit { .. })),
            "bad name is refused"
        );
        app.dispatch(Action::ClearLine);
        type_text(&mut app, "DXVK_HUD=fps");
        assert!(app.modal.is_none());
        goto(&mut app, PageRow::AddDll);
        app.dispatch(Action::Select);
        type_text(&mut app, "Version.dll");
        let g = app.library.get("m").unwrap().clone();
        assert_eq!(g.env[0].key, "DXVK_HUD");
        assert_eq!(g.dll_override_string(), "version=n,b");
        goto(&mut app, PageRow::Dll(0));
        app.dispatch(Action::Right);
        assert_eq!(
            app.screen,
            Screen::GameOpts,
            "←→ on a DLL row changes its mode"
        );
        assert_eq!(
            app.library.get("m").unwrap().dll_override_string(),
            "version=n"
        );

        // Mods: the loader DLL next to the game, a launch option.
        app.dispatch(Action::NextTab);
        assert_eq!(app.screen, Screen::Mods);
        assert_eq!(app.page_loaders, vec!["dinput8".to_string()]);
        goto(&mut app, PageRow::Loader("dinput8".into()));
        app.dispatch(Action::Select);
        assert_eq!(
            app.library.get("m").unwrap().dll_override_string(),
            "version=n;dinput8=n,b"
        );
        goto(&mut app, PageRow::AddLaunch);
        app.dispatch(Action::Select);
        assert!(matches!(app.modal, Some(Modal::FilePicker(_))));
        app.modal = app.game_pick_done(GamePick::LaunchOption("m".into()), loader.clone());
        app.dispatch(Action::ClearLine);
        type_text(&mut app, "Modded (loader)");
        let g = app.library.get("m").unwrap().clone();
        assert_eq!(g.launch_options[0].name, "Modded (loader)");
        assert_eq!(g.launch_options[0].exe, loader);
        assert!(app.detail_buttons().contains(&Hit::LaunchOpt(0)));

        // Every launch gets the variables and overrides.
        let p = app.prepare_run(&g, &loader, "", false).unwrap();
        let env: Vec<String> = p
            .cmd
            .get_envs()
            .map(|(k, v)| format!("{}={}", k.to_string_lossy(), v.unwrap().to_string_lossy()))
            .collect();
        assert!(env.contains(&"DXVK_HUD=fps".into()), "{env:?}");
        assert!(env
            .iter()
            .any(|e| e.starts_with("WINEDLLOVERRIDES=version=n;dinput8=n,b")));

        // winecfg: Proton's prefix made first, then started directly; not playtime.
        app.screen = Screen::GameOpts;
        goto(&mut app, PageRow::Winecfg);
        app.dispatch(Action::Select);
        assert_eq!(app.tool_runs.get("m").map(String::as_str), Some("winecfg"));
        let deadline = Instant::now() + Duration::from_secs(20);
        while app.running.contains_key("m") && Instant::now() < deadline {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) {
                app.on_event(ev);
            }
        }
        assert!(!app.running.contains_key("m") && app.tool_runs.is_empty());
        let g = app.library.get("m").unwrap();
        assert_eq!((g.playtime_secs, g.last_played), (0, None));
        let called = fs::read_to_string(&calls).unwrap();
        assert!(
            called.contains("runinprefix winecfg | version=n;dinput8=n,b | fps"),
            "{called}"
        );
        assert!(app.paths.logs().join("modded-tools.log").is_file());

        // Removing entries; Esc goes back to the game page on the same button.
        goto(&mut app, PageRow::Env(0));
        app.dispatch(Action::Delete);
        assert!(app.library.get("m").unwrap().env.is_empty());
        // The controller's X (Edit) opens a chooser; Remove there removes the launch option.
        app.open_page(Screen::Mods);
        goto(&mut app, PageRow::Launch(0));
        app.dispatch(Action::Edit);
        assert!(matches!(
            app.modal,
            Some(Modal::Confirm {
                kind: ConfirmKind::PageEntry(PageRow::Launch(0)),
                ..
            })
        ));
        app.dispatch(Action::Right);
        app.dispatch(Action::Right);
        app.dispatch(Action::Select);
        assert!(app.library.get("m").unwrap().launch_options.is_empty());
        assert!(!app.detail_buttons().contains(&Hit::LaunchOpt(0)));
        app.dispatch(Action::Back);
        assert_eq!(app.screen, Screen::Details);
        assert_eq!(app.detail_buttons()[app.detail_sel], Hit::Mods);
        let _ = fs::remove_dir_all(&app.paths.data);
    }

    /// No 32-bit libraries on the host (the GPD report: "lib/ld-linux.so.2: could not open"):
    /// GE-Proton with WoW64 support runs in WoW64 mode; older builds get a clear error for 32-bit programs.
    #[test]
    fn proton_without_lib32() {
        use std::os::unix::fs::PermissionsExt;
        if runners::Arch::host() != runners::Arch::X86_64 && crate::emu::x86().is_none() {
            return; // x86 Proton can't run on this computer at all
        }
        let app = test_app("lib32");
        let _env = env_lock();
        std::env::set_var("PLAY_KILLER_LD32", "/nonexistent/ld-linux.so.2");
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            std::env::set_var("DISPLAY", ":0");
        }
        let make_runner = |name: &str, script: &str| -> PathBuf {
            let root = app.paths.data.join(name);
            fs::create_dir_all(root.join("files/bin")).unwrap();
            fs::create_dir_all(root.join("files/lib/wine/i386-unix")).unwrap();
            fs::write(root.join("proton"), script).unwrap();
            for f in ["proton", "files/bin/wine"] {
                if !root.join(f).exists() {
                    fs::write(root.join(f), "").unwrap();
                }
                fs::set_permissions(root.join(f), fs::Permissions::from_mode(0o755)).unwrap();
            }
            root
        };
        let ge10 = make_runner(
            "ge10",
            "#!/bin/sh\n# if os.environ.get(\"PROTON_USE_WOW64\")\nexit 0\n",
        );
        let ge9 = make_runner("ge9", "#!/bin/sh\nexit 0\n");
        // a 32-bit PE (machine i386)
        let mut pe = vec![0u8; 0x48];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x40;
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x44..0x46].copy_from_slice(&0x14cu16.to_le_bytes());
        let exe = app.paths.data.join("setup32.exe");
        fs::write(&exe, &pe).unwrap();
        assert_eq!(runners::pe_is_32bit(&exe), Some(true));
        let mut game = Game {
            id: "w".into(),
            name: "WoW".into(),
            exe: exe.clone(),
            runner: ge10,
            runner_kind: RunnerKind::Proton,
            prefix: app.paths.data.join("prefixes/w"),
            ..Default::default()
        };
        let wow = |c: &std::process::Command| {
            c.get_envs()
                .any(|(k, v)| k == "PROTON_USE_WOW64" && v == Some(std::ffi::OsStr::new("1")))
        };
        let p = app
            .prepare_run(&game, &exe, "", true)
            .unwrap_or_else(|e| panic!("{:?}", e));
        assert!(wow(&p.cmd), "WoW64 mode for the program");
        assert!(wow(p.init.as_ref().unwrap()), "and for creating the prefix");
        assert!(fs::read_to_string(&p.log).unwrap().contains("WoW64 mode"));

        game.runner = ge9;
        let err = app
            .prepare_run(&game, &exe, "", true)
            .err()
            .expect("32-bit program blocked");
        assert!(err
            .iter()
            .any(|p| p.what.contains("32-bit Windows program")));
        let why = diagnose::explain(
            Some(1),
            "wine: lib/ld-linux.so.2: could not open\n0024:err:steam:run_process Failed to create process L\"x\": 2",
            RunnerKind::Proton,
            &game.prefix,
            Some(true),
        );
        assert!(
            why[0].what.contains("32-bit libraries"),
            "{:?}",
            why[0].what
        );
        std::env::remove_var("PLAY_KILLER_LD32");
        let _ = fs::remove_dir_all(&app.paths.data);
    }

    fn cat_app(tag: &str) -> App {
        let mut app = test_app(tag);
        for (i, (name, cats)) in [
            ("Alpha", vec!["RPG"]),
            ("Bravo", vec!["RPG", "Favorites"]),
            ("Charlie", vec![]),
        ]
        .into_iter()
        .enumerate()
        {
            app.library.games.push(Game {
                id: format!("g{i}"),
                name: name.into(),
                categories: cats.into_iter().map(String::from).collect(),
                ..Default::default()
            });
        }
        app.library.categories = vec!["Favorites".into(), "RPG".into()];
        app
    }

    #[test]
    fn side_menu_navigation_and_folding() {
        let mut app = cat_app("side");
        assert!(app.sidebar_shown(), "shown by default");
        let rows = app.side_rows();
        // ALL GAMES, FAVORITES, Bravo, RPG, Alpha, Bravo, UNCATEGORIZED, Charlie
        assert_eq!(rows.len(), 8);
        assert!(matches!(
            &rows[0],
            SideRow::Header {
                shelf: Shelf::All,
                collapsible: false,
                count: 3
            }
        ));
        assert!(matches!(
            &rows[7],
            SideRow::Game {
                shelf: Shelf::Uncategorized,
                index: 2
            }
        ));
        // Left from the grid's first column enters the side menu
        app.grid_cols = 3;
        app.dispatch(Action::Left);
        assert!(app.side_focus);
        // moving onto RPG shows it in the grid
        app.side_sel = 0;
        for _ in 0..3 {
            app.dispatch(Action::Down);
        }
        assert_eq!(app.shelf, Shelf::Cat("RPG".into()));
        assert_eq!(app.visible().len(), 2);
        // Enter on a header folds it, and it stays folded (saved)
        app.dispatch(Action::Select);
        assert!(app.shelf_collapsed(&Shelf::Cat("RPG".into())));
        assert_eq!(app.side_rows().len(), 6);
        assert!(app.settings.collapsed.contains(&"rpg".to_string()));
        app.dispatch(Action::Select);
        assert_eq!(app.side_rows().len(), 8, "Enter again opens it");
        // a game row selects that game; Enter opens it
        app.dispatch(Action::Down);
        assert_eq!(app.selected_game().unwrap().name, "Alpha");
        app.dispatch(Action::Select);
        assert_eq!(app.screen, Screen::Details);
        assert_eq!(app.detail_id, "g0");
        // Right goes back to the grid; F3 hides the menu
        app.screen = Screen::Library;
        app.dispatch(Action::Right);
        assert!(!app.side_focus);
        app.dispatch(Action::Sidebar);
        assert!(!app.settings.sidebar && !app.sidebar_shown());
        app.dispatch(Action::Left);
        assert!(!app.side_focus, "no side menu to enter when hidden");
        // ] cycles categories like the 10-foot tabs
        app.set_shelf(Shelf::All);
        app.dispatch(Action::NextTab);
        assert_eq!(app.shelf, Shelf::Cat("Favorites".into()));
        app.dispatch(Action::PrevTab);
        app.dispatch(Action::PrevTab);
        assert_eq!(app.shelf, Shelf::Uncategorized);
    }

    #[test]
    fn category_popup_picks_creates_renames_deletes() {
        let mut app = cat_app("catpop");
        app.open_form(Some("g2"));
        app.form.focus = F_CATS;
        app.dispatch(Action::Select);
        assert!(matches!(
            app.modal,
            Some(Modal::Categories { pick: Some(_), .. })
        ));
        // tick RPG (row 1)
        app.dispatch(Action::Down);
        app.dispatch(Action::Select);
        // create "Indie" from the last row
        app.dispatch(Action::End);
        app.dispatch(Action::Select);
        assert!(matches!(app.modal, Some(Modal::TextEdit { .. })));
        for c in "Indie".chars() {
            app.dispatch(Action::Char(c));
        }
        app.dispatch(Action::Select);
        assert!(
            matches!(app.modal, Some(Modal::Categories { .. })),
            "back in the popup"
        );
        assert_eq!(app.library.categories, ["Favorites", "RPG", "Indie"]);
        // move Indie up, then close: the form gets the ticked labels in the user's order
        app.dispatch(Action::PrevTab);
        assert_eq!(app.library.categories, ["Favorites", "Indie", "RPG"]);
        app.dispatch(Action::Back);
        assert!(app.modal.is_none());
        assert_eq!(app.form.categories, ["Indie", "RPG"]);
        // saving the form files the game
        std::fs::write(app.paths.data.join("c.exe"), "MZ").unwrap();
        app.form.path = app.paths.data.join("c.exe").display().to_string();
        app.runners = vec![crate::runners::Runner {
            name: "w".into(),
            kind: RunnerKind::Wine,
            path: "/usr/bin/wine".into(),
            root: "/usr".into(),
            base: None,
            source: "test",
            arch: None,
        }];
        app.form.runner = 0;
        app.form_submit();
        assert_eq!(app.library.get("g2").unwrap().categories, ["Indie", "RPG"]);
        // manage from Options: rename RPG → Role-playing, then delete Favorites
        app.open_categories(None);
        app.dispatch(Action::End);
        app.dispatch(Action::Up); // RPG
        app.dispatch(Action::Edit);
        app.dispatch(Action::ClearLine);
        for c in "Role-playing".chars() {
            app.dispatch(Action::Char(c));
        }
        app.dispatch(Action::Select);
        assert!(app.library.get("g0").unwrap().categories == ["Role-playing"]);
        app.dispatch(Action::Home);
        app.dispatch(Action::Delete);
        assert!(matches!(app.modal, Some(Modal::Confirm { .. })));
        app.dispatch(Action::Left); // "Delete"
        app.dispatch(Action::Select);
        assert!(matches!(
            app.modal,
            Some(Modal::Categories { pick: None, .. })
        ));
        assert_eq!(app.library.categories, ["Indie", "Role-playing"]);
        assert_eq!(app.library.games.len(), 3, "games are kept");
        app.dispatch(Action::Back);
        assert!(matches!(app.modal, Some(Modal::Options)));
    }

    #[test]
    fn tenfoot_tabs_and_clicks() {
        use ratatui::backend::TestBackend;
        let mut app = cat_app("tabs");
        app.ui_mode = UiMode::TenFoot;
        assert!(!app.sidebar_shown(), "no side menu in 10-foot mode");
        let mut term = ratatui::Terminal::new(TestBackend::new(160, 45)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let tab = app
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::ShelfTab(2))
            .map(|(r, _)| *r)
            .expect("a tab per category");
        app.dispatch(Action::Click(tab.x + 1, tab.y + 1));
        assert_eq!(app.shelf, Shelf::Cat("RPG".into()));
        app.dispatch(Action::NextTab);
        assert_eq!(app.shelf, Shelf::Uncategorized);
        assert_eq!(app.selected_game().unwrap().name, "Charlie");
        // desktop: clicking a header opens/folds it, clicking a game twice opens it
        app.ui_mode = UiMode::Desktop;
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let row = |app: &App, i: usize| {
            app.hits
                .iter()
                .find(|(_, h)| *h == Hit::SideRow(i))
                .map(|(r, _)| (r.x + 2, r.y))
                .unwrap()
        };
        let (x, y) = row(&app, 1);
        app.dispatch(Action::Click(x, y));
        assert!(app.shelf_collapsed(&Shelf::Cat("Favorites".into())));
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let (x, y) = row(&app, 3); // RPG › Alpha (Favorites is folded)
        app.dispatch(Action::Click(x, y));
        assert_eq!(app.screen, Screen::Library);
        app.dispatch(Action::Click(x, y));
        assert_eq!(app.screen, Screen::Details);
        assert_eq!(app.detail_id, "g0");
        // the hide button
        app.screen = Screen::Library;
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let r = app
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::SideToggle)
            .unwrap()
            .0;
        app.dispatch(Action::Click(r.x, r.y));
        assert!(!app.settings.sidebar);
    }

    #[test]
    fn pretty_names() {
        assert_eq!(
            pretty_name(Path::new("/x/setup_cool_game.exe")),
            "Cool Game"
        );
        assert_eq!(pretty_name(Path::new("/x/doom.exe")), "Doom");
        assert_eq!(pretty_name(Path::new("/x/setup.exe")), "setup");
    }

    #[test]
    fn mods_install_toggle_reorder_remove() {
        use crate::gamecfg::{GamePick, PageRow};
        let mut app = test_app("modflow");
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        let dir = app.paths.data.join("games/modflow");
        fs::create_dir_all(dir.join("Data")).unwrap();
        fs::write(dir.join("Game.exe"), b"MZ").unwrap();
        fs::write(dir.join("Data/tex.dds"), "original").unwrap();
        app.library.games.push(Game {
            id: "mf".into(),
            name: "Mod Flow".into(),
            exe: dir.join("Game.exe"),
            ..Default::default()
        });
        app.detail_id = "mf".into();
        app.screen = Screen::Details;
        app.activate(Hit::Mods, false);
        assert_eq!(app.screen, Screen::Mods);
        let wait = |app: &mut App| {
            let ev = rx
                .recv_timeout(Duration::from_secs(20))
                .expect("mod job finished");
            app.on_event(ev);
        };
        let downloads = app.paths.data.join("dl");
        fs::create_dir_all(&downloads).unwrap();

        // An archive wrapped in one folder: the folder is skipped, and the replaced file is
        // backed up.
        let a = downloads.join("Better Textures-123-1-0-1700000000.zip");
        crate::mods::tests::zip_of(
            &a,
            &[
                ("Better Textures/Data/tex.dds", "better"),
                ("Better Textures/dinput8.dll", "asi"),
            ],
        );
        app.game_pick_done(GamePick::ModArchive("mf".into()), a);
        assert!(app.mod_job.is_some());
        wait(&mut app);
        let Some(Modal::ModInstall { staged, strip, .. }) = &app.modal else {
            panic!("install popup: {:?}", app.modal.is_some())
        };
        assert_eq!(staged.name, "Better Textures");
        assert!(*strip);
        let ui = crate::ui::tests::screen_text(&mut app, 110, 34);
        assert!(
            ui.contains("INSTALL MOD")
                && ui.contains("Keep top folder")
                && ui.contains("backed up"),
            "{ui}"
        );
        app.dispatch(Action::Select); // Install
        assert!(app.modal.is_none());
        wait(&mut app);
        assert_eq!(
            fs::read_to_string(dir.join("Data/tex.dds")).unwrap(),
            "better"
        );
        assert_eq!(app.page_mods.mods.len(), 1);
        assert_eq!(app.page_loaders, vec!["dinput8".to_string()]);
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|t| t.0.contains("dinput8.dll")));

        // A second mod from a folder, replacing the first one's texture.
        let b = downloads.join("Sharper");
        fs::create_dir_all(b.join("data")).unwrap();
        fs::write(b.join("data/TEX.dds"), "sharper").unwrap();
        app.game_pick_done(GamePick::ModFolder("mf".into()), b);
        wait(&mut app);
        app.dispatch(Action::Select);
        wait(&mut app);
        assert_eq!(
            fs::read_to_string(dir.join("Data/tex.dds")).unwrap(),
            "sharper"
        );
        assert_eq!(app.page_mods.overridden(0), 1);

        // Moving the first mod later makes it win.
        app.page_sel = app
            .page_rows()
            .iter()
            .position(|r| *r == PageRow::Mod(0))
            .unwrap();
        app.page_entry_choice(PageRow::Mod(0), "Move down");
        wait(&mut app);
        assert_eq!(app.page_rows()[app.page_sel], PageRow::Mod(1));
        assert_eq!(app.page_mods.mods[1].name, "Better Textures");
        assert_eq!(
            fs::read_to_string(dir.join("Data/tex.dds")).unwrap(),
            "better"
        );

        // Switching it off brings the other mod's file back.
        app.dispatch(Action::Select);
        wait(&mut app);
        assert!(!app.page_mods.mods[1].enabled);
        assert_eq!(
            fs::read_to_string(dir.join("Data/tex.dds")).unwrap(),
            "sharper"
        );

        // Removing both restores the game's own file.
        for _ in 0..2 {
            app.page_sel = app
                .page_rows()
                .iter()
                .position(|r| *r == PageRow::Mod(0))
                .unwrap();
            app.dispatch(Action::Delete);
            assert!(matches!(
                app.modal,
                Some(Modal::Confirm {
                    kind: ConfirmKind::RemoveMod { .. },
                    ..
                })
            ));
            app.dispatch(Action::Select);
            wait(&mut app);
        }
        assert!(app.page_mods.mods.is_empty());
        assert_eq!(
            fs::read_to_string(dir.join("Data/tex.dds")).unwrap(),
            "original"
        );
        assert!(!dir.join("dinput8.dll").exists());
        assert!(app
            .page_rows()
            .get(app.page_sel)
            .is_some_and(PageRow::selectable));

        // Cancelling the popup throws the unpacked copy away.
        let c = downloads.join("loose.zip");
        crate::mods::tests::zip_of(&c, &[("readme.txt", "hi")]);
        app.game_pick_done(GamePick::ModArchive("mf".into()), c);
        wait(&mut app);
        app.dispatch(Action::Back);
        let store = app.paths.mods().join("mf");
        let left: Vec<_> = fs::read_dir(&store)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_dir())
            .collect();
        assert!(left.iter().all(|e| e.file_name() == "backup"), "{:?}", left);
    }

    #[test]
    fn native_programs_and_flatpaks() {
        use std::os::unix::fs::PermissionsExt;
        let mut app = test_app("native");
        let _env = env_lock();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        let base = app.paths.data.join("native");
        let bin = base.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let out = base.join("out.txt");
        let script = |p: &Path, tag: &str| {
            fs::write(
                p,
                format!(
                    "#!/bin/sh\necho \"{tag} $* | $DUCK\" >> '{}'\nexit 0\n",
                    out.display()
                ),
            )
            .unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
        };
        let emu = base.join("My_Emu-1.2-x86_64.AppImage");
        script(&emu, "appimage");
        script(&bin.join("flatpak"), "flatpak");
        let fp = base.join("flatpak");
        fs::create_dir_all(fp.join("app/org.duckstation.DuckStation/current")).unwrap();
        std::env::set_var("PLAY_KILLER_FLATPAK_DIRS", &fp);
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut path = std::ffi::OsString::from(bin.as_os_str());
        path.push(":");
        path.push(&old_path);
        std::env::set_var("PATH", &path);
        let run = |app: &mut App, id: &str| {
            app.launch(id);
            assert!(app.running.contains_key(id), "{:?}", app.modal.is_some());
            let deadline = Instant::now() + Duration::from_secs(20);
            while app.running.contains_key(id) && Instant::now() < deadline {
                if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) {
                    app.on_event(ev);
                }
            }
            assert!(!app.running.contains_key(id));
        };

        // An AppImage: Linux is the choice after every Wine/Proton build; no Type or Prefix.
        app.open_form(None);
        app.form.focus = F_RUNNER;
        app.dispatch(Action::Left);
        assert!(app.form_native());
        assert!(!app.form_rows().contains(&F_PREFIX) && !app.form_rows().contains(&F_TYPE));
        app.form.path = emu.display().to_string();
        app.form.args = "-fullscreen 'my game.iso'".into();
        app.form_submit();
        assert!(app.modal.is_none(), "{:?}", app.modal.is_some());
        let g = app.library.games.last().unwrap().clone();
        assert_eq!(
            (g.name.as_str(), g.runner_kind),
            ("My Emu", RunnerKind::Native)
        );
        assert_eq!(g.prefix, PathBuf::new());
        app.library.get_mut(&g.id).unwrap().env = vec![library::EnvVar {
            key: "DUCK".into(),
            value: "quack".into(),
        }];
        run(&mut app, &g.id);
        assert!(app.modal.is_none());
        let log = fs::read_to_string(app.paths.logs().join("my-emu.log")).unwrap();
        assert!(
            log.contains("# runner:  Linux program") && !log.contains("WINEDEBUG"),
            "{log}"
        );
        assert!(app.library.get(&g.id).unwrap().last_played.is_some());

        // A Flatpak emulator picked from the list of installed apps.
        app.open_form(None);
        app.form.runner = app.runners.len();
        app.form.focus = F_PATH;
        app.dispatch(Action::Select);
        let Some(Modal::AppPick { found, .. }) = &app.modal else {
            panic!("app list")
        };
        assert_eq!(found[0].name, "DuckStation");
        app.dispatch(Action::Select);
        assert_eq!(
            (
                app.form.path.as_str(),
                app.form.args.as_str(),
                app.form.name.as_str()
            ),
            ("flatpak", "run org.duckstation.DuckStation", "DuckStation")
        );
        app.form.args += " -batch";
        app.form_submit();
        if let Some(Modal::Message { text, .. }) = &app.modal {
            panic!("{text}");
        }
        let d = app
            .library
            .games
            .iter()
            .find(|g| g.name == "DuckStation")
            .expect("added")
            .clone();
        assert_eq!(app.runner_text(&d), "DuckStation (Flatpak)");
        run(&mut app, &d.id);
        let ran = fs::read_to_string(&out).unwrap();
        assert!(
            ran.contains("appimage -fullscreen my game.iso | quack"),
            "{ran}"
        );
        assert!(
            ran.contains("flatpak run org.duckstation.DuckStation -batch |"),
            "{ran}"
        );

        // Editing keeps it Linux; a missing Flatpak app is explained before launching.
        app.open_form(Some(&d.id));
        assert!(app.form_native());
        app.library.get_mut(&d.id).unwrap().args = "run org.example.Missing".into();
        app.launch(&d.id);
        let Some(Modal::Message { text, .. }) = &app.modal else {
            panic!("expected an explanation")
        };
        assert!(
            text.contains("flatpak install flathub org.example.Missing"),
            "{text}"
        );
        std::env::set_var("PATH", old_path);
        std::env::remove_var("PLAY_KILLER_FLATPAK_DIRS");
    }

    #[test]
    fn emulator_games_and_rom_folders() {
        use std::os::unix::fs::PermissionsExt;
        let mut app = test_app("roms");
        let _env = env_lock();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        let base = app.paths.data.join("roms");
        let bin = base.join("bin");
        let roms = base.join("PS1 games");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(roms.join("Spyro")).unwrap();
        let out = base.join("args.txt");
        let emu = bin.join("duckstation-qt");
        fs::write(
            &emu,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > '{}'\n",
                out.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&emu, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            roms.join("Spyro/Spyro the Dragon (USA).cue"),
            "FILE \"Spyro the Dragon (USA).bin\" BINARY\n",
        )
        .unwrap();
        fs::write(roms.join("Spyro/Spyro the Dragon (USA).bin"), "x").unwrap();
        for n in 1..=2 {
            fs::write(
                roms.join(format!("Parasite Eve (USA) (Disc {}).chd", n)),
                "x",
            )
            .unwrap();
        }
        fs::write(roms.join("Ridge Racer (USA).chd"), "x").unwrap();

        // One game: the emulator, then its game file; the name follows the file.
        app.open_form(None);
        app.form.runner = app.runners.len();
        app.form.path = emu.display().to_string();
        app.form.name = "DuckStation".into();
        assert!(app.form_rows().contains(&F_ROM) && app.form_rows().contains(&F_SCAN));
        let rom = roms.join("Ridge Racer (USA).chd");
        assert!(app.pick_done(PickTarget::FormRom, rom.clone()).is_none());
        assert_eq!(app.form.name, "Ridge Racer");
        assert_eq!(app.settings.rom_dir.as_deref(), Some(roms.as_path()));
        app.form_submit();
        assert!(app.modal.is_none());
        let g = app
            .library
            .games
            .iter()
            .find(|g| g.name == "Ridge Racer")
            .unwrap()
            .clone();
        assert_eq!(g.rom.as_deref(), Some(rom.as_path()));
        assert_eq!(app.runner_text(&g), "DuckStation");
        app.launch(&g.id);
        let deadline = Instant::now() + Duration::from_secs(20);
        while app.running.contains_key(&g.id) && Instant::now() < deadline {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) {
                app.on_event(ev);
            }
        }
        assert_eq!(
            fs::read_to_string(&out)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            ["-batch", "-fullscreen", "--", rom.to_str().unwrap()]
        );

        // A folder: the rest are listed (not Ridge Racer, already added); one is left out.
        app.open_form(None);
        app.form.runner = app.runners.len();
        app.form.path = emu.display().to_string();
        let Some(Modal::RomScan { games, .. }) = app.pick_done(PickTarget::RomFolder, roms.clone())
        else {
            panic!("no scan results");
        };
        let names: Vec<(&str, usize)> = games.iter().map(|g| (g.name.as_str(), g.discs)).collect();
        assert_eq!(names, [("Parasite Eve", 2), ("Spyro the Dragon", 1)]);
        app.modal = app.pick_done(PickTarget::RomFolder, roms.clone());
        app.dispatch(Action::Down);
        app.dispatch(Action::Down);
        app.dispatch(Action::Down);
        app.dispatch(Action::Select); // untick Spyro
        app.dispatch(Action::Home);
        app.dispatch(Action::Select);
        assert!(app.modal.is_none());
        let added: Vec<&Game> = app
            .library
            .games
            .iter()
            .filter(|g| g.name == "Parasite Eve" || g.name == "Spyro the Dragon")
            .collect();
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].categories, ["PlayStation"]);
        assert!(added[0]
            .rom
            .as_ref()
            .unwrap()
            .ends_with("Parasite Eve (USA) (Disc 1).chd"));
        assert_eq!(app.screen, Screen::Library);

        // The Saves screen lists DuckStation once: its entries share their backups.
        app.open_saves();
        let rows: Vec<String> = app
            .page_rows()
            .into_iter()
            .filter_map(|r| match r {
                crate::gamecfg::PageRow::SaveGame(id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 1);
        let g = app.library.get(&rows[0]).unwrap().clone();
        assert_eq!(app.saves_name(&g), "DuckStation · 2 games");
        assert_eq!(app.sharing(&g).len(), 2);
    }

    #[test]
    fn saves_menu_backup_restore_and_found() {
        use crate::gamecfg::PageRow;
        let mut app = test_app("saves");
        let _env = env_lock();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tx = tx;
        let base = app.paths.data.join("savetest");
        let slot = base.join("slots");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("slot1.sav"), "level 3").unwrap();
        app.library.games.push(Game {
            id: "sv".into(),
            name: "Save Test".into(),
            runner_kind: RunnerKind::Native,
            exe: "/bin/true".into(),
            saves: vec![library::SaveLoc {
                path: slot.clone(),
                label: "slots".into(),
                how: library::SaveHow::Added,
            }],
            ..Default::default()
        });
        app.library.games.push(Game {
            id: "other".into(),
            name: "Another".into(),
            runner_kind: RunnerKind::Native,
            exe: "/bin/true".into(),
            ..Default::default()
        });
        let wait = |app: &mut App| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while app.save_job.is_some() && Instant::now() < deadline {
                if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) {
                    app.on_event(ev);
                }
            }
            assert!(app.save_job.is_none());
        };
        let select = |app: &mut App, row: PageRow| {
            app.page_sel = app.page_rows().iter().position(|r| *r == row).unwrap();
            app.dispatch(Action::Select);
        };

        // The Saves screen lists games with saves first and opens a game's page.
        app.activate(Hit::TopSaves, false);
        assert_eq!(app.screen, Screen::Saves);
        let rows = app.page_rows();
        let games: Vec<&PageRow> = rows
            .iter()
            .filter(|r| matches!(r, PageRow::SaveGame(_)))
            .collect();
        assert_eq!(games[0], &PageRow::SaveGame("sv".into()));
        select(&mut app, PageRow::SaveGame("sv".into()));
        assert_eq!(
            (app.screen, app.detail_id.as_str()),
            (Screen::GameSaves, "sv")
        );
        assert!(app.page_rows().contains(&PageRow::SaveLoc(0)));

        // Back up, change the save, restore: the old save is back and the newer one kept.
        select(&mut app, PageRow::BackupNow);
        wait(&mut app);
        assert_eq!(app.save_info["sv"].backups.len(), 1);
        fs::write(slot.join("slot1.sav"), "level 9").unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        select(&mut app, PageRow::Backup(0));
        assert!(matches!(
            app.modal,
            Some(Modal::Confirm {
                kind: ConfirmKind::RestoreSave { .. },
                ..
            })
        ));
        app.dispatch(Action::Select);
        wait(&mut app);
        assert_eq!(
            fs::read_to_string(slot.join("slot1.sav")).unwrap(),
            "level 3"
        );
        let b = &app.save_info["sv"].backups;
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].kind, "before-restore");

        // Deleting a backup asks first.
        app.page_sel = app
            .page_rows()
            .iter()
            .position(|r| *r == PageRow::Backup(1))
            .unwrap();
        app.dispatch(Action::Delete);
        app.dispatch(Action::Select);
        assert_eq!(app.save_info["sv"].backups.len(), 1);

        // After a session, found folders are added and the saves are backed up.
        let found = base.join("Saved Games/Studio/Game");
        fs::create_dir_all(&found).unwrap();
        fs::write(found.join("profile.dat"), "x").unwrap();
        app.on_event(AppEvent::SavesFound {
            game_id: "sv".into(),
            dirs: vec![found.clone(), slot.join("sub")],
        });
        let g = app.library.get("sv").unwrap();
        assert_eq!(g.saves.len(), 2);
        assert_eq!(g.saves[1].how, library::SaveHow::Found);
        std::thread::sleep(Duration::from_millis(1100));
        app.running.insert("sv".into(), Instant::now());
        app.on_event(AppEvent::GameExited {
            id: "sv".into(),
            secs: 60,
            code: Some(0),
        });
        wait(&mut app);
        let b = &app.save_info["sv"].backups;
        assert_eq!((b.len(), b[0].kind.as_str()), (2, "auto"));

        // Removing a location only stops backing it up; Back returns to the Saves screen.
        app.page_sel = app
            .page_rows()
            .iter()
            .position(|r| *r == PageRow::SaveLoc(1))
            .unwrap();
        app.dispatch(Action::Delete);
        assert_eq!(app.library.get("sv").unwrap().saves.len(), 1);
        assert!(found.join("profile.dat").exists());
        app.go_back();
        assert_eq!(app.screen, Screen::Saves);
        assert_eq!(
            app.page_rows()[app.page_sel],
            PageRow::SaveGame("sv".into())
        );
    }

    #[test]
    fn guide_button_menu() {
        use crate::overlay::View;
        use std::io::BufRead;
        let mut app = test_app("guide");
        for (id, name) in [("g", "Guide Game"), ("h", "Other")] {
            app.library.games.push(Game {
                id: id.into(),
                name: name.into(),
                ..Default::default()
            });
        }
        let first = app.selected_game().map(|g| g.id.clone());
        app.running.insert("g".into(), Instant::now());
        let press = |app: &mut App, input| {
            app.on_pad(PadSignal {
                input,
                repeat: false,
            })
        };
        // Off by default: a game running means the launcher's menus ignore the controller.
        assert!(!app.settings.ingame_menu);
        for i in [
            PadInput::DPadRight,
            PadInput::A,
            PadInput::Start,
            PadInput::Guide,
        ] {
            press(&mut app, i);
        }
        assert!(app.modal.is_none() && app.guide_menu.is_none());
        assert_eq!(app.selected_game().map(|g| g.id.clone()), first);

        app.settings.ingame_menu = true;
        // Without Gamescope (no overlay connected) Guide explains why nothing opens.
        press(&mut app, PadInput::Guide);
        assert!(app.guide_menu.is_none());
        assert!(app.toast.as_ref().unwrap().0.contains("Gamescope"));

        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        theirs
            .set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        let mut overlay = std::io::BufReader::new(theirs);
        let mut last = || {
            let mut v = None;
            let mut line = String::new();
            while overlay.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
                v = Some(serde_json::from_str::<View>(line.trim()).unwrap());
                line.clear();
            }
            v.expect("the overlay was sent a view")
        };
        app.on_event(AppEvent::OverlayConnected("g".into(), ours));
        // Only Guide opens it.
        press(&mut app, PadInput::Y);
        assert!(app.guide_menu.is_none());
        press(&mut app, PadInput::Guide);
        let menu = last().menu.expect("menu shown");
        assert_eq!(menu.title, "Guide Game");
        assert!(menu.rows[0].selected);
        assert_eq!(menu.rows.len(), crate::ingame::Item::ALL.len());
        // Guide (or B) closes it again.
        press(&mut app, PadInput::Guide);
        assert!(app.guide_menu.is_none());
        assert!(last().menu.is_none());
        // Close game asks first.
        press(&mut app, PadInput::Guide);
        press(&mut app, PadInput::DPadUp);
        let menu = last().menu.unwrap();
        assert!(menu.rows[5].selected && menu.rows[5].danger);
        press(&mut app, PadInput::A);
        assert!(last().menu.unwrap().rows[5].label.contains("again"));
        assert!(app.stopping.is_empty());
        app.pgids.insert("g".into(), i32::MAX - 7);
        // (a process group that doesn't exist, so nothing real is signalled)
        press(&mut app, PadInput::A);
        assert!(app.stopping.contains("g"));
        assert!(app.guide_menu.is_none());
        assert!(last().menu.is_none());
        // The game ends: its overlay is forgotten.
        app.on_event(AppEvent::GameExited {
            id: "g".into(),
            secs: 5,
            code: Some(0),
        });
        assert!(app.overlays.is_empty());
        // No game running: the controller drives the launcher again.
        press(&mut app, PadInput::Guide);
        assert!(app.guide_menu.is_none());
    }

    #[test]
    fn overlay_inside_gamescope() {
        let mut app = test_app("overlay-cmd");
        let mut g = Game {
            id: "o".into(),
            name: "O".into(),
            ..Default::default()
        };
        // Desktop UI: Gamescope only when the game asks for it.
        let (tools, sock) = app.launch_tools(&g, false);
        assert!(!tools.gamescope && sock.is_none());
        g.tools.gamescope = true;
        let (tools, sock) = app.launch_tools(&g, false);
        assert!(tools.inside.is_empty() && sock.is_none(), "menu is off");
        app.settings.ingame_menu = true;
        let (tools, sock) = app.launch_tools(&g, false);
        let sock = sock.unwrap();
        let pre = tools.prefix(false);
        let dash = pre.iter().position(|a| a == "--").unwrap();
        assert_eq!(pre[dash + 2], "--overlay");
        assert_eq!(pre[dash + 3], sock.to_string_lossy());
        assert_eq!(pre.last().unwrap(), "--");
        // Installers and prefix tools never get it.
        let (tools, sock) = app.launch_tools(&g, true);
        assert!(tools.inside.is_empty() && sock.is_none());
        // Not saved with the game.
        assert!(!serde_json::to_string(&tools).unwrap().contains("overlay"));
    }
}
