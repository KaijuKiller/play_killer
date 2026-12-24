//! A game's "Proton options" and "Mods" pages: environment variables, DLL overrides, winecfg,
//! runtimes through winetricks, extra launch options, running programs in the game's prefix,
//! and switching on the mod-loader DLLs found next to the game.

use crate::app::{
    spawn_tracked, Action, App, AppEvent, FilePicker, Modal, PickTarget, Run, RunInfo, Screen,
    TextTarget, EXE_EXTS,
};
use crate::diagnose;
use crate::library::{self, DllMode, EnvVar, Game, LaunchOption};
use crate::runners::{self, RunnerKind};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Instant;

/// DLLs that mod loaders put next to a game in place of a Windows DLL (ASI Loader, BepInEx,
/// ReShade, script extenders, ENB, dgVoodoo…). Wine loads its own copy of these unless told
/// otherwise, which is why such mods "do nothing" under Wine.
pub const LOADER_DLLS: &[&str] = &[
    "d3d8",
    "d3d9",
    "d3d10",
    "d3d11",
    "d3d12",
    "dbghelp",
    "ddraw",
    "dinput",
    "dinput8",
    "dsound",
    "dxgi",
    "iphlpapi",
    "msacm32",
    "msvfw32",
    "opengl32",
    "version",
    "winhttp",
    "wininet",
    "winmm",
    "xinput1_3",
    "xinput1_4",
    "xinput9_1_0",
];

/// winetricks verbs offered on the Proton options page, with a short description.
pub const RUNTIMES: &[(&str, &str)] = &[
    ("vcrun2022", "Visual C++ 2015–2022 runtime"),
    ("vcrun2013", "Visual C++ 2013 runtime"),
    ("vcrun2010", "Visual C++ 2010 runtime"),
    ("vcrun2008", "Visual C++ 2008 runtime"),
    ("d3dcompiler_47", "Direct3D shader compiler 47"),
    ("d3dx9", "DirectX 9 extras (d3dx9_*)"),
    ("xact", "XACT audio (older games)"),
    ("dotnet48", ".NET Framework 4.8 (some mod managers; slow)"),
    ("dotnetdesktop8", ".NET 8 desktop runtime (newer mod tools)"),
    ("xna40", "XNA Framework 4.0 (older indie games)"),
    ("physx", "NVIDIA PhysX"),
    ("corefonts", "Microsoft core fonts"),
];

/// One line of the Proton options or Mods page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageRow {
    Section(&'static str),
    Info(String),
    Winecfg,
    Runtimes,
    OpenPrefix,
    Env(usize),
    AddEnv,
    Dll(usize),
    AddDll,
    OpenGame,
    RunExe,
    Launch(usize),
    AddLaunch,
    /// A mod-loader DLL found next to the game (lower-case name without `.dll`).
    Loader(String),
    /// Gamescope, MangoHud or GameMode on or off.
    Tool(crate::tools::Tool),
    GamescopeArgs,
    /// RAM the game may use (`Tools::memory_limit_gb`).
    MemoryLimit,
    /// Hide the game from the library's lists, or show it again.
    Hide,
    /// Add (or remove) the game's entry in the desktop's applications menu.
    DesktopShortcut,
    /// Add the game to Steam as a non-Steam game.
    SteamShortcut,
    /// The folder mods are installed into.
    ModRoot,
    /// An installed mod (index into the load order).
    Mod(usize),
    AddModArchive,
    AddModFolder,
    /// A save location of the game (index into `saves::locations`).
    SaveLoc(usize),
    AddSaveLoc,
    BackupNow,
    AutoBackup,
    /// A backup of the game (index into its backups, newest first).
    Backup(usize),
    OpenBackups,
    /// Saves screen: the backups folder, how many automatic backups to keep, back up all.
    SavesDir,
    SavesKeep,
    BackupAll,
    /// Saves screen: a game (its id).
    SaveGame(String),
}

impl PageRow {
    pub fn selectable(&self) -> bool {
        !matches!(self, PageRow::Section(_) | PageRow::Info(_))
    }

    /// A row of the Saves screens (handled in `savescfg`).
    pub fn is_saves(&self) -> bool {
        matches!(
            self,
            PageRow::SaveLoc(_)
                | PageRow::AddSaveLoc
                | PageRow::BackupNow
                | PageRow::AutoBackup
                | PageRow::Backup(_)
                | PageRow::OpenBackups
                | PageRow::SavesDir
                | PageRow::SavesKeep
                | PageRow::BackupAll
                | PageRow::SaveGame(_)
        )
    }
}

/// Text typed on the game pages.
#[derive(Debug, Clone)]
pub enum GameText {
    /// `KEY=value`, new (None) or replacing entry `index`.
    Env {
        id: String,
        index: Option<usize>,
    },
    /// A DLL name to override.
    Dll {
        id: String,
    },
    /// The name of a launch option, new (None, for `exe`) or renaming entry `index`.
    LaunchName {
        id: String,
        exe: PathBuf,
        index: Option<usize>,
    },
    LaunchArgs {
        id: String,
        index: usize,
    },
    /// A new name for installed mod `index`.
    ModName {
        id: String,
        index: usize,
    },
    GamescopeArgs {
        id: String,
    },
    MemoryLimit {
        id: String,
    },
}

/// Files picked on the game pages.
#[derive(Debug, Clone)]
pub enum GamePick {
    /// Run a program once in the game's prefix.
    RunExe(String),
    /// Add a program as a launch option.
    LaunchOption(String),
    /// Install a mod from an archive.
    ModArchive(String),
    /// Install a mod from a folder.
    ModFolder(String),
    /// The folder mods are installed into.
    ModRoot(String),
    /// A save folder to add to a game.
    SaveLoc(String),
    /// The folder save backups go to.
    SavesDir,
}

/// Mod-loader DLLs in `dir` (names without `.dll`, lower case, sorted).
pub fn detect_loaders(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let stem = name.strip_suffix(".dll")?.to_string();
            LOADER_DLLS.contains(&stem.as_str()).then_some(stem)
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The folder holding the game's program.
pub fn game_dir(g: &Game) -> Option<PathBuf> {
    g.exe.parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
}

/// "Proton" or "Wine", for page and button names.
pub fn runner_word(kind: RunnerKind) -> &'static str {
    match kind {
        RunnerKind::Proton => "Proton",
        RunnerKind::Wine => "Wine",
        RunnerKind::Native => "Linux",
    }
}

impl App {
    /// The rows of the open game page.
    pub fn page_rows(&self) -> Vec<PageRow> {
        if matches!(self.screen, Screen::Saves | Screen::GameSaves) {
            return self.saves_rows();
        }
        let Some(g) = self.detail_game() else {
            return vec![];
        };
        let mut v = Vec::new();
        match self.screen {
            Screen::GameOpts if g.runner_kind == RunnerKind::Native => {
                tool_rows(g, &mut v);
                v.push(PageRow::Section("Environment variables"));
                v.extend((0..g.env.len()).map(PageRow::Env));
                v.push(PageRow::AddEnv);
            }
            Screen::GameOpts => {
                tool_rows(g, &mut v);
                v.push(PageRow::Section("Tools"));
                v.extend([PageRow::Winecfg, PageRow::Runtimes, PageRow::OpenPrefix]);
                v.push(PageRow::Section("Environment variables"));
                v.extend((0..g.env.len()).map(PageRow::Env));
                v.push(PageRow::AddEnv);
                v.push(PageRow::Section("DLL overrides"));
                v.extend((0..g.dll_overrides.len()).map(PageRow::Dll));
                v.push(PageRow::AddDll);
            }
            Screen::Mods => {
                let native = g.runner_kind == RunnerKind::Native;
                v.push(PageRow::Section("Files"));
                v.push(PageRow::OpenGame);
                if !native {
                    v.push(PageRow::RunExe);
                }
                v.push(PageRow::Section("Installed mods"));
                v.push(PageRow::ModRoot);
                v.extend((0..self.page_mods.mods.len()).map(PageRow::Mod));
                v.extend([PageRow::AddModArchive, PageRow::AddModFolder]);
                v.push(PageRow::Section("Launch options"));
                v.extend((0..g.launch_options.len()).map(PageRow::Launch));
                v.push(PageRow::AddLaunch);
                if native {
                    return v;
                }
                v.push(PageRow::Section("Mod loaders"));
                if self.page_loaders.is_empty() {
                    v.push(PageRow::Info(
                        "No mod-loader DLLs next to the game yet (dinput8.dll, winhttp.dll, version.dll, dxgi.dll…).".into(),
                    ));
                } else {
                    v.extend(self.page_loaders.iter().cloned().map(PageRow::Loader));
                }
            }
            _ => {}
        }
        v
    }

    fn toggle_tool(&mut self, id: &str, t: crate::tools::Tool) {
        let Some(g) = self.library.get_mut(id) else {
            return;
        };
        g.tools.toggle(t);
        let on = g.tools.on(t);
        self.save_library();
        let missing = on
            && !(t == crate::tools::Tool::MangoHud
                && self.library.get(id).is_some_and(|g| g.tools.gamescope))
            && runners::which(t.program()).is_none();
        if missing {
            self.toast(
                format!(
                    "{} on — but it isn't installed: {}",
                    t.name(),
                    crate::distro::install(&[match t {
                        crate::tools::Tool::GameMode => crate::distro::Pkg::GameMode,
                        crate::tools::Tool::MangoHud => crate::distro::Pkg::MangoHud,
                        crate::tools::Tool::Gamescope => crate::distro::Pkg::Gamescope,
                    }])
                ),
                true,
            );
        } else {
            self.toast(
                format!("{} {}", t.name(), if on { "on" } else { "off" }),
                false,
            );
        }
    }

    /// Opens the Proton options (`Screen::GameOpts`) or Mods page of the game on show.
    pub fn open_page(&mut self, screen: Screen) {
        self.page_loaders = self
            .detail_game()
            .and_then(game_dir)
            .map(|d| detect_loaders(&d))
            .unwrap_or_default();
        self.page_mods = crate::mods::Store::open(self.paths.mods().join(&self.detail_id)).list;
        if screen == Screen::GameSaves {
            let id = self.detail_id.clone();
            self.refresh_saves(&id);
        }
        self.screen = screen;
        self.page_sel = self
            .page_rows()
            .iter()
            .position(PageRow::selectable)
            .unwrap_or(0);
    }

    fn page_step(&mut self, down: bool) {
        let rows = self.page_rows();
        let mut i = self.page_sel;
        loop {
            i = if down {
                i + 1
            } else {
                match i.checked_sub(1) {
                    Some(i) => i,
                    None => return,
                }
            };
            match rows.get(i) {
                None => return,
                Some(r) if r.selectable() => {
                    self.page_sel = i;
                    return;
                }
                _ => {}
            }
        }
    }

    pub fn page_action(&mut self, a: Action) {
        let rows = self.page_rows();
        let row = rows.get(self.page_sel).cloned();
        match a {
            Action::Up | Action::BackTab => self.page_step(false),
            Action::Down | Action::Tab => self.page_step(true),
            Action::Home => self.page_sel = rows.iter().position(PageRow::selectable).unwrap_or(0),
            Action::End => self.page_sel = rows.iter().rposition(PageRow::selectable).unwrap_or(0),
            Action::PageUp => (0..8).for_each(|_| self.page_step(false)),
            Action::PageDown => (0..8).for_each(|_| self.page_step(true)),
            Action::PrevTab | Action::NextTab | Action::Left | Action::Right => {
                // The game's three pages, in the order of their buttons.
                const PAGES: [Screen; 3] = [Screen::GameOpts, Screen::Mods, Screen::GameSaves];
                let fwd = matches!(a, Action::NextTab | Action::Right);
                let other = PAGES
                    .iter()
                    .position(|s| *s == self.screen)
                    .map(|i| PAGES[(i + if fwd { 1 } else { 2 }) % 3]);
                // ←→ change a DLL override's mode or the number of backups kept; elsewhere
                // they switch pages like [ ].
                match (&row, a) {
                    (Some(PageRow::Dll(i)), Action::Left | Action::Right) => {
                        self.cycle_dll(*i, a == Action::Right)
                    }
                    (Some(PageRow::SavesKeep), Action::Left | Action::Right) => {
                        self.saves_keep_step(fwd)
                    }
                    _ => {
                        if let Some(o) = other {
                            if self.screen == Screen::GameSaves {
                                self.saves_return = Screen::Details;
                            }
                            self.open_page(o)
                        }
                    }
                }
            }
            Action::Select => {
                if let Some(r) = row {
                    self.page_activate(r);
                }
            }
            Action::Edit => {
                if let Some(r) = row {
                    self.page_edit(r);
                }
            }
            Action::Delete => {
                if let Some(r) = row {
                    self.page_delete(r);
                }
            }
            Action::Play => {
                let id = self.detail_id.clone();
                self.launch(&id);
            }
            Action::Back | Action::Quit => match self.screen {
                Screen::Saves => self.screen = Screen::Library,
                Screen::GameSaves if self.saves_return == Screen::Saves => self.open_saves(),
                _ => self.back_to_details(),
            },
            Action::Options => self.modal = Some(Modal::Options),
            _ => {}
        }
    }

    fn back_to_details(&mut self) {
        let from = match self.screen {
            Screen::Mods => crate::app::Hit::Mods,
            Screen::GameSaves => crate::app::Hit::Saves,
            _ => crate::app::Hit::GameOpts,
        };
        self.screen = Screen::Details;
        self.detail_sel = self
            .detail_buttons()
            .iter()
            .position(|h| *h == from)
            .unwrap_or(0);
    }

    /// Clicked row `i` of a game page: select it, or press it if it was selected already.
    pub fn page_click(&mut self, i: usize) {
        let rows = self.page_rows();
        let Some(r) = rows.get(i).filter(|r| r.selectable()).cloned() else {
            return;
        };
        if self.page_sel == i {
            self.page_activate(r);
        } else {
            self.page_sel = i;
        }
    }

    fn page_activate(&mut self, row: PageRow) {
        if row.is_saves() {
            return self.saves_activate(row);
        }
        let id = self.detail_id.clone();
        let Some(g) = self.library.get(&id).cloned() else {
            return;
        };
        match row {
            PageRow::Winecfg => self.launch_run(
                &id,
                Run::Tool {
                    exe: PathBuf::from("winecfg"),
                    args: String::new(),
                    label: "winecfg".into(),
                },
            ),
            PageRow::Runtimes => {
                self.modal = Some(Modal::Runtimes {
                    id,
                    checked: vec![false; RUNTIMES.len()],
                    sel: 0,
                })
            }
            PageRow::OpenPrefix => {
                let dir = runners::drive_c(g.runner_kind, &g.prefix);
                if dir.is_dir() {
                    self.open_folder(&dir);
                } else {
                    self.error(
                        "The prefix isn't set up yet",
                        format!(
                            "{} doesn't exist yet. It's created the first time the game or winecfg runs.",
                            dir.display()
                        ),
                    );
                }
            }
            PageRow::Tool(t) => self.toggle_tool(&id, t),
            PageRow::Hide => {
                let hidden = !g.hidden;
                if let Some(gm) = self.library.get_mut(&id) {
                    gm.hidden = hidden;
                }
                self.save_library();
                self.fix_shelf();
                self.toast(
                    if hidden {
                        format!("{} is hidden: it's listed under Hidden only", g.name)
                    } else {
                        format!("{} is back in the library", g.name)
                    },
                    false,
                );
            }
            PageRow::DesktopShortcut => {
                let file = crate::shortcuts::desktop_file(&g);
                if file.exists() {
                    crate::shortcuts::remove_desktop(&g);
                    self.toast("Removed from the applications menu", false);
                } else {
                    match crate::shortcuts::add_desktop(&g) {
                        Ok(_) => {
                            self.toast(format!("{} is in your applications menu", g.name), false)
                        }
                        Err(e) => self.error("Couldn't add the shortcut", format!("{e:#}")),
                    }
                }
            }
            PageRow::SteamShortcut => {
                match crate::shortcuts::add_steam(&g) {
                    Ok(n) => self.toast(
                        format!(
                        "Added to Steam{} — it shows up under Non-Steam games when Steam starts",
                        if n > 1 { format!(" ({} accounts)", n) } else { String::new() }
                    ),
                        false,
                    ),
                    Err(e) => self.error("Couldn't add the game to Steam", format!("{e:#}")),
                }
            }
            PageRow::GamescopeArgs => self.text_modal(
                "Gamescope options (e.g. -f -W 2560 -H 1440 -r 60)",
                g.tools.gamescope_args(),
                GameText::GamescopeArgs { id },
            ),
            PageRow::MemoryLimit => self.text_modal(
                "Memory limit in GB (0: no limit)",
                g.tools.memory_limit_gb.to_string(),
                GameText::MemoryLimit { id },
            ),
            PageRow::Env(i) => self.entry_text(PageRow::Env(i)),
            PageRow::AddEnv => self.text_modal(
                "New variable (NAME=value)",
                String::new(),
                GameText::Env { id, index: None },
            ),
            PageRow::Dll(i) => self.cycle_dll(i, true),
            PageRow::AddDll => self.text_modal(
                "DLL to override (e.g. dinput8)",
                String::new(),
                GameText::Dll { id },
            ),
            PageRow::OpenGame => match game_dir(&g) {
                Some(d) => self.open_folder(&d),
                None => self.error(
                    "Game folder not found",
                    format!(
                        "{} isn't a folder.",
                        g.exe.parent().unwrap_or(Path::new("")).display()
                    ),
                ),
            },
            PageRow::RunExe => self.pick_exe(&g, GamePick::RunExe(id)),
            PageRow::Launch(i) => self.launch_run(&id, Run::Option(i)),
            PageRow::AddLaunch => self.pick_exe(&g, GamePick::LaunchOption(id)),
            PageRow::Loader(name) => {
                let on = g
                    .dll_override(&name)
                    .map(|o| o.mode != DllMode::Builtin && o.mode != DllMode::Disabled)
                    .unwrap_or(false);
                let mode = (!on).then_some(DllMode::NativeBuiltin);
                if let Some(gm) = self.library.get_mut(&id) {
                    gm.set_dll_override(&name, mode);
                }
                self.save_library();
                self.toast(
                    if on {
                        format!("{}.dll: Wine's own copy again", name)
                    } else {
                        format!("{}.dll: the game's copy is loaded first now", name)
                    },
                    false,
                );
            }
            PageRow::ModRoot => {
                if !self.page_mods.mods.is_empty() {
                    return self.toast(
                        "Remove the installed mods before choosing another folder",
                        true,
                    );
                }
                let start = self
                    .mod_root(&g)
                    .or_else(dirs::home_dir)
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::Game(GamePick::ModRoot(id)),
                    &[],
                    true,
                )));
            }
            PageRow::Mod(i) => {
                let Some(m) = self.page_mods.mods.get(i) else {
                    return;
                };
                let (on, name) = (!m.enabled, m.name.clone());
                let label = format!(
                    "{} {}",
                    if on { "Switching on" } else { "Switching off" },
                    name
                );
                self.mod_job(&id, label, move |s| {
                    s.set_enabled(i, on)?;
                    Ok(if on {
                        format!("{} is on", name)
                    } else {
                        format!("{} is off — the game's own files are back", name)
                    })
                });
            }
            PageRow::AddModArchive | PageRow::AddModFolder => {
                if self.mod_root(&g).is_none() {
                    return self.error(
                        "Game folder not found",
                        "Choose the folder to install mods into first (the \"Install into\" row).",
                    );
                }
                let folder = row == PageRow::AddModFolder;
                let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
                let start = dirs::download_dir().filter(|d| d.is_dir()).unwrap_or(home);
                let (target, exts): (GamePick, &'static [&'static str]) = if folder {
                    (GamePick::ModFolder(id), &[])
                } else {
                    (GamePick::ModArchive(id), crate::mods::ARCHIVE_EXTS)
                };
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::Game(target),
                    exts,
                    folder,
                )));
            }
            PageRow::Section(_) | PageRow::Info(_) => {}
            _ => {}
        }
    }

    /// E / the controller's X: what to do with an entry, or the row's normal action.
    fn page_edit(&mut self, row: PageRow) {
        match row {
            PageRow::Env(_)
            | PageRow::Dll(_)
            | PageRow::Launch(_)
            | PageRow::Mod(_)
            | PageRow::SaveLoc(_)
            | PageRow::Backup(_) => {
                self.modal = Some(Modal::Confirm {
                    kind: crate::app::ConfirmKind::PageEntry(row),
                    sel: 0,
                })
            }
            other => self.page_activate(other),
        }
    }

    /// A button of the entry chooser opened by `page_edit`.
    pub fn page_entry_choice(&mut self, row: PageRow, choice: &str) {
        let id = self.detail_id.clone();
        match (choice, &row) {
            ("Remove" | "Delete", _) => self.page_delete(row),
            ("Open folder" | "Restore", _) => self.saves_activate(row),
            ("Rename", PageRow::Mod(i)) => {
                if let Some(m) = self.page_mods.mods.get(*i) {
                    let name = m.name.clone();
                    self.text_modal(
                        "Name for this mod",
                        name,
                        GameText::ModName { id, index: *i },
                    );
                }
            }
            (dir @ ("Move up" | "Move down"), PageRow::Mod(i)) => {
                let (i, up) = (*i, dir == "Move up");
                let n = self.page_mods.mods.len();
                if (up && i == 0) || (!up && i + 1 >= n) {
                    return;
                }
                let name = self.page_mods.mods[i].name.clone();
                if self.mod_job(&id, format!("Moving {}", name), move |s| {
                    s.move_mod(i, up)?;
                    Ok(format!(
                        "{} now loads {}",
                        name,
                        if up { "earlier" } else { "later" }
                    ))
                }) {
                    // Follow the mod to its new place.
                    if up {
                        self.page_sel -= 1;
                    } else {
                        self.page_sel += 1;
                    }
                }
            }
            ("Rename", PageRow::Launch(i)) => {
                let Some(o) = self.library.get(&id).and_then(|g| g.launch_options.get(*i)) else {
                    return;
                };
                let (name, exe) = (o.name.clone(), o.exe.clone());
                self.text_modal(
                    "Name for this launch option",
                    name,
                    GameText::LaunchName {
                        id,
                        exe,
                        index: Some(*i),
                    },
                );
            }
            _ => self.entry_text(row),
        }
    }

    /// Edits an entry's text: a variable, or a launch option's arguments.
    fn entry_text(&mut self, row: PageRow) {
        let id = self.detail_id.clone();
        let Some(g) = self.library.get(&id).cloned() else {
            return;
        };
        match row {
            PageRow::Env(i) => {
                if let Some(e) = g.env.get(i) {
                    self.text_modal(
                        "Edit variable (NAME=value)",
                        format!("{}={}", e.key, e.value),
                        GameText::Env { id, index: Some(i) },
                    );
                }
            }
            PageRow::Launch(i) => {
                if let Some(o) = g.launch_options.get(i) {
                    self.text_modal(
                        &format!("Arguments for {}", o.name),
                        o.args.clone(),
                        GameText::LaunchArgs { id, index: i },
                    );
                }
            }
            other => self.page_activate(other),
        }
    }

    fn page_delete(&mut self, row: PageRow) {
        if row.is_saves() {
            return self.saves_delete(row);
        }
        let id = self.detail_id.clone();
        if let PageRow::Mod(i) = row {
            if let Some(m) = self.page_mods.mods.get(i) {
                self.modal = Some(Modal::Confirm {
                    kind: crate::app::ConfirmKind::RemoveMod {
                        game_id: id,
                        index: i,
                        name: m.name.clone(),
                    },
                    sel: 0,
                });
            }
            return;
        }
        let Some(g) = self.library.get_mut(&id) else {
            return;
        };
        let msg = match row {
            PageRow::Env(i) if i < g.env.len() => format!("Removed {}", g.env.remove(i).key),
            PageRow::Dll(i) if i < g.dll_overrides.len() => {
                format!(
                    "Removed the override for {}.dll",
                    g.dll_overrides.remove(i).name
                )
            }
            PageRow::Launch(i) if i < g.launch_options.len() => {
                format!("Removed {}", g.launch_options.remove(i).name)
            }
            PageRow::Loader(name) => {
                g.set_dll_override(&name, None);
                format!("{}.dll: Wine's own copy again", name)
            }
            _ => return,
        };
        self.save_library();
        let n = self.page_rows().len();
        // Stay on the same spot, or the nearest row above it that can be selected.
        if self.page_sel >= n || !self.page_rows()[self.page_sel].selectable() {
            self.page_sel = self.page_sel.min(n.saturating_sub(1));
            if !self
                .page_rows()
                .get(self.page_sel)
                .is_some_and(PageRow::selectable)
            {
                self.page_step(false);
            }
        }
        self.toast(msg, false);
    }

    fn cycle_dll(&mut self, i: usize, forward: bool) {
        let id = self.detail_id.clone();
        if let Some(o) = self
            .library
            .get_mut(&id)
            .and_then(|g| g.dll_overrides.get_mut(i))
        {
            o.mode = if forward {
                o.mode.next()
            } else {
                // previous = next four times
                (0..DllMode::ALL.len() - 1).fold(o.mode, |m, _| m.next())
            };
        }
        self.save_library();
    }

    fn text_modal(&mut self, title: &str, value: String, t: GameText) {
        self.modal = Some(Modal::TextEdit {
            title: title.into(),
            value,
            target: TextTarget::Game(t),
            secret: false,
        });
    }

    fn pick_exe(&mut self, g: &Game, p: GamePick) {
        let start = game_dir(g)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        self.modal = Some(Modal::FilePicker(FilePicker::new(
            start,
            PickTarget::Game(p),
            EXE_EXTS,
            false,
        )));
    }

    /// Typed text from a game page confirmed with Enter.
    pub fn game_text_done(&mut self, t: GameText, title: String, value: String) -> Option<Modal> {
        let again = |t: GameText, value: String| {
            Some(Modal::TextEdit {
                title: title.clone(),
                value,
                target: TextTarget::Game(t),
                secret: false,
            })
        };
        match t {
            GameText::GamescopeArgs { id } => {
                let v = value.trim().to_string();
                let g = self.library.get_mut(&id)?;
                g.tools.gamescope_args = if v == crate::tools::DEFAULT_GAMESCOPE_ARGS {
                    String::new()
                } else {
                    v
                };
                self.save_library();
            }
            GameText::MemoryLimit { ref id } => {
                let v = value.trim().trim_end_matches(['G', 'g', 'B', 'b']).trim();
                let gb = match v {
                    "" => 0,
                    v => match v.parse::<u32>() {
                        Ok(n) if n <= 4096 => n,
                        _ => {
                            self.toast("Type a whole number of GB, or 0 for no limit", true);
                            return again(t, value);
                        }
                    },
                };
                let g = self.library.get_mut(id)?;
                g.tools.memory_limit_gb = gb;
                let name = g.name.clone();
                self.save_library();
                self.toast(
                    if gb == 0 {
                        format!("{name}: no memory limit")
                    } else {
                        format!("{name} may use {gb} GB of RAM")
                    },
                    false,
                );
            }
            GameText::Env { id, index } => {
                let v = value.trim();
                if v.is_empty() {
                    return None;
                }
                let (k, val) = v.split_once('=').unwrap_or((v, ""));
                let k = k.trim().to_string();
                if !library::env_key_ok(&k) {
                    self.toast(
                        "Use NAME=value; the name has letters, digits and _ only",
                        true,
                    );
                    return again(GameText::Env { id, index }, value);
                }
                let e = EnvVar {
                    key: k.clone(),
                    value: val.to_string(),
                };
                let g = self.library.get_mut(&id)?;
                // Setting a name that's already listed replaces that entry.
                let at = index.or_else(|| g.env.iter().position(|x| x.key == k));
                match at {
                    Some(i) if i < g.env.len() => g.env[i] = e,
                    _ => g.env.push(e),
                }
                g.env.dedup_by(|a, b| a.key == b.key);
                self.save_library();
                self.toast(format!("{} set", k), false);
                self.select_row(|r| matches!(r, PageRow::AddEnv));
            }
            GameText::Dll { id } => {
                let names: Vec<String> = value
                    .split([',', ';', ' '])
                    .filter(|s| !s.trim().is_empty())
                    .map(library::dll_name)
                    .collect::<Option<_>>()
                    .unwrap_or_default();
                if names.is_empty() {
                    self.toast("Type a DLL name such as dinput8 or version.dll", true);
                    return again(GameText::Dll { id }, value);
                }
                let g = self.library.get_mut(&id)?;
                for n in &names {
                    if g.dll_override(n).is_none() {
                        g.set_dll_override(n, Some(DllMode::NativeBuiltin));
                    }
                }
                self.save_library();
                self.toast(
                    format!(
                        "{} → game's copy, then Wine's (←→ changes it)",
                        names.join(", ")
                    ),
                    false,
                );
                self.select_row(|r| matches!(r, PageRow::AddDll));
            }
            GameText::LaunchName { id, exe, index } => {
                let name = value.trim().to_string();
                if name.is_empty() {
                    return again(GameText::LaunchName { id, exe, index }, value);
                }
                let g = self.library.get_mut(&id)?;
                match index.and_then(|i| g.launch_options.get_mut(i)) {
                    Some(o) => o.name = name.clone(),
                    None => g.launch_options.push(LaunchOption {
                        name: name.clone(),
                        exe,
                        args: String::new(),
                    }),
                }
                self.save_library();
                self.toast(
                    if index.is_some() {
                        format!("Renamed to \"{}\"", name)
                    } else {
                        format!(
                            "Added \"{}\" — it's a Play button on the game's page now",
                            name
                        )
                    },
                    false,
                );
                self.select_row(|r| matches!(r, PageRow::AddLaunch));
            }
            GameText::LaunchArgs { id, index } => {
                if let Some(o) = self
                    .library
                    .get_mut(&id)
                    .and_then(|g| g.launch_options.get_mut(index))
                {
                    o.args = value.trim().to_string();
                }
                self.save_library();
            }
            GameText::ModName { id, index } => {
                let name = value.trim().to_string();
                if name.is_empty() {
                    return again(GameText::ModName { id, index }, value);
                }
                self.mod_job(&id, "Renaming".into(), move |s| {
                    s.rename(index, &name)?;
                    Ok(format!("Renamed to \"{}\"", name))
                });
            }
        }
        None
    }

    fn select_row(&mut self, f: impl Fn(&PageRow) -> bool) {
        if let Some(i) = self.page_rows().iter().position(f) {
            self.page_sel = i;
        }
    }

    /// A program picked on a game page.
    pub fn game_pick_done(&mut self, t: GamePick, p: PathBuf) -> Option<Modal> {
        match t {
            GamePick::RunExe(id) => {
                let label = p
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "the program".into());
                self.launch_run(
                    &id,
                    Run::Tool {
                        exe: p,
                        args: String::new(),
                        label,
                    },
                );
                None
            }
            GamePick::LaunchOption(id) => {
                let name = crate::app::pretty_name(&p);
                Some(Modal::TextEdit {
                    title: "Name for this launch option".into(),
                    value: name,
                    target: TextTarget::Game(GameText::LaunchName {
                        id,
                        exe: p,
                        index: None,
                    }),
                    secret: false,
                })
            }
            GamePick::ModArchive(id) | GamePick::ModFolder(id) => {
                let g = self.library.get(&id)?.clone();
                let root = self.mod_root(&g)?;
                let label = format!(
                    "Unpacking {}",
                    p.file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default()
                );
                if !self.mod_busy(&id) {
                    self.mod_job = Some((id.clone(), label));
                    let dir = self.paths.mods().join(&id);
                    self.spawn(move || AppEvent::ModStaged {
                        result: crate::mods::Store::open(dir)
                            .stage(&p, &root)
                            .map_err(|e| format!("{:#}", e)),
                        game_id: id,
                    });
                }
                None
            }
            t @ (GamePick::SaveLoc(_) | GamePick::SavesDir) => self.saves_pick_done(t, p),
            GamePick::ModRoot(id) => {
                let mut store = crate::mods::Store::open(self.paths.mods().join(&id));
                if !store.list.mods.is_empty() {
                    self.toast(
                        "Remove the installed mods before choosing another folder",
                        true,
                    );
                    return None;
                }
                let game = self.library.get(&id).and_then(game_dir);
                store.list.root = (game.as_deref() != Some(p.as_path())).then(|| p.clone());
                match store.save() {
                    Ok(()) => {
                        self.page_mods = store.list;
                        self.toast(format!("Mods go into {}", p.display()), false);
                    }
                    Err(e) => self.error("Couldn't save the mod list", format!("{:#}", e)),
                }
                None
            }
        }
    }

    /// The folder mods are installed into: the one chosen on the Mods page, else the game's.
    pub fn mod_root(&self, g: &Game) -> Option<PathBuf> {
        self.page_mods.root.clone().or_else(|| game_dir(g))
    }

    /// Whether a mod change can't start now (another is running, or the game is); says why.
    fn mod_busy(&mut self, id: &str) -> bool {
        if let Some((_, l)) = &self.mod_job {
            let msg = format!("Wait for \"{}\" to finish", l);
            self.toast(msg, true);
            true
        } else if self.running.contains_key(id) || self.tool_runs.contains_key(id) {
            self.toast("Stop the game before changing its mods", true);
            true
        } else {
            false
        }
    }

    /// Runs a change to a game's mods in the background; `f` returns the message to show.
    /// Returns false if it couldn't start.
    fn mod_job<F>(&mut self, id: &str, label: String, f: F) -> bool
    where
        F: FnOnce(&mut crate::mods::Store) -> anyhow::Result<String> + Send + 'static,
    {
        if self.mod_busy(id) {
            return false;
        }
        self.mod_job = Some((id.to_string(), label));
        let (dir, game_id) = (self.paths.mods().join(id), id.to_string());
        self.spawn(move || {
            let mut store = crate::mods::Store::open(dir);
            AppEvent::ModsDone {
                game_id,
                result: f(&mut store).map_err(|e| format!("{:#}", e)),
            }
        });
        true
    }

    /// Buttons of the mod install popup.
    pub fn mod_install_buttons(staged: &crate::mods::Staged, strip: bool) -> Vec<&'static str> {
        match (&staged.wrapper, strip) {
            (Some(_), true) => vec!["Install", "Keep top folder", "Cancel"],
            (Some(_), false) => vec!["Install", "Skip top folder", "Cancel"],
            (None, _) => vec!["Install", "Cancel"],
        }
    }

    /// The popup shown once a mod is unpacked.
    pub fn mod_install_action(
        &mut self,
        game_id: String,
        staged: crate::mods::Staged,
        mut strip: bool,
        mut sel: usize,
        a: Action,
    ) -> Option<Modal> {
        let buttons = Self::mod_install_buttons(&staged, strip);
        let discard = |app: &App, staged: &crate::mods::Staged| {
            crate::mods::Store::open(app.paths.mods().join(&game_id)).discard(&staged.id);
        };
        match a {
            Action::Left | Action::Up | Action::BackTab => sel = sel.saturating_sub(1),
            Action::Right | Action::Down | Action::Tab => sel = (sel + 1).min(buttons.len() - 1),
            Action::Back | Action::Quit => {
                discard(self, &staged);
                return None;
            }
            Action::Select => match buttons[sel.min(buttons.len() - 1)] {
                "Install" => {
                    let Some(root) = self
                        .library
                        .get(&game_id)
                        .cloned()
                        .and_then(|g| self.mod_root(&g))
                    else {
                        discard(self, &staged);
                        self.error("Game folder not found", "Nothing was installed.");
                        return None;
                    };
                    let name = staged.name.clone();
                    let st = staged.clone();
                    let started =
                        self.mod_job(&game_id, format!("Installing {}", name), move |s| {
                            let r = s.install(&st, &st.name, strip, &root)?;
                            let mut msg = format!(
                                "Installed {}: {} file{}",
                                name,
                                r.files,
                                if r.files == 1 { "" } else { "s" }
                            );
                            if r.replaced > 0 {
                                msg += &format!(" ({} of the game's backed up)", r.replaced);
                            }
                            if r.conflicts > 0 {
                                msg += &format!(", {} replacing other mods'", r.conflicts);
                            }
                            Ok(msg)
                        });
                    if !started {
                        return Some(Modal::ModInstall {
                            game_id,
                            staged,
                            strip,
                            sel,
                        });
                    }
                    return None;
                }
                "Cancel" => {
                    discard(self, &staged);
                    return None;
                }
                _ => strip = !strip,
            },
            _ => {}
        }
        Some(Modal::ModInstall {
            game_id,
            staged,
            strip,
            sel,
        })
    }

    /// A mod was unpacked: ask how to install it.
    pub fn mod_staged(&mut self, game_id: String, result: Result<crate::mods::Staged, String>) {
        self.mod_job = None;
        match result {
            Ok(staged) => {
                if self.modal.is_some() {
                    // Something else is open; don't lose it — the copy is thrown away instead.
                    crate::mods::Store::open(self.paths.mods().join(&game_id)).discard(&staged.id);
                    return self.toast(
                        "The mod wasn't installed: close the popup and try again",
                        true,
                    );
                }
                self.modal = Some(Modal::ModInstall {
                    game_id,
                    strip: staged.strip_default,
                    staged,
                    sel: 0,
                });
            }
            Err(e) => self.error("Couldn't read the mod", e),
        }
    }

    /// A mod job finished: refresh the page and say how it went.
    pub fn mods_done(&mut self, game_id: String, result: Result<String, String>) {
        self.mod_job = None;
        let mut extra = String::new();
        if self.detail_id == game_id {
            self.page_mods = crate::mods::Store::open(self.paths.mods().join(&game_id)).list;
            let before = std::mem::take(&mut self.page_loaders);
            self.page_loaders = self
                .detail_game()
                .and_then(game_dir)
                .map(|d| detect_loaders(&d))
                .unwrap_or_default();
            let new: Vec<String> = self
                .page_loaders
                .iter()
                .filter(|l| !before.contains(l))
                .filter(|l| {
                    self.detail_game()
                        .and_then(|g| g.dll_override(l).cloned())
                        .is_none()
                })
                .map(|l| format!("{}.dll", l))
                .collect();
            if !new.is_empty() {
                extra = format!(
                    " — it brings {}: tick it under Mod loaders so Wine loads it",
                    new.join(", ")
                );
            }
            let n = self.page_rows().len();
            if self.page_sel >= n {
                self.page_sel = n.saturating_sub(1);
            }
            if !self
                .page_rows()
                .get(self.page_sel)
                .is_some_and(PageRow::selectable)
            {
                self.page_step(false);
            }
        }
        match result {
            Ok(msg) => self.toast(msg + &extra, false),
            Err(e) => self.error("The mod change didn't finish", e),
        }
    }

    /// Uninstalls mod `index` of a game (after the confirmation).
    pub fn remove_mod(&mut self, game_id: &str, index: usize) {
        let name = self
            .page_mods
            .mods
            .get(index)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "the mod".into());
        self.mod_job(game_id, format!("Removing {}", name), move |s| {
            s.remove(index)?;
            Ok(format!("Removed {}; the game's own files are back", name))
        });
    }

    /// The winetricks runtime picker.
    pub fn runtimes_action(
        &mut self,
        id: String,
        mut checked: Vec<bool>,
        mut sel: usize,
        a: Action,
    ) -> Option<Modal> {
        let install = RUNTIMES.len(); // the last row
        match a {
            Action::Up | Action::BackTab => sel = sel.saturating_sub(1),
            Action::Down | Action::Tab => sel = (sel + 1).min(install),
            Action::Home => sel = 0,
            Action::End => sel = install,
            Action::Select if sel == install => {
                let verbs: Vec<&str> = RUNTIMES
                    .iter()
                    .zip(&checked)
                    .filter(|(_, on)| **on)
                    .map(|((v, _), _)| *v)
                    .collect();
                if verbs.is_empty() {
                    self.toast("Tick at least one runtime first", false);
                } else {
                    self.run_winetricks(&id, &verbs);
                    return None;
                }
            }
            Action::Select | Action::Char(' ') => {
                if let Some(c) = checked.get_mut(sel) {
                    *c = !*c;
                }
            }
            Action::Back | Action::Quit => return None,
            _ => {}
        }
        Some(Modal::Runtimes { id, checked, sel })
    }

    /// Installs runtimes into the game's prefix with winetricks, in the background.
    pub fn run_winetricks(&mut self, id: &str, verbs: &[&str]) {
        let Some(g) = self.library.get(id).cloned() else {
            return;
        };
        if self.running.contains_key(id) {
            return self.toast(
                format!("{} is running — stop it before installing runtimes", g.name),
                false,
            );
        }
        let missing = crate::winetricks::missing_helpers(|c| runners::which(c).is_some());
        if !missing.is_empty() {
            let names: Vec<&str> = missing
                .iter()
                .map(|p| match p {
                    crate::distro::Pkg::Cabextract => "cabextract",
                    _ => "a downloader (curl, wget or aria2c)",
                })
                .collect();
            return self.error(
                &format!("winetricks needs {}", names.join(" and ")),
                format!(
                    "Most runtimes come as .cab files that winetricks unpacks with cabextract, and it downloads them from Microsoft. Install {} ({}), then try again.",
                    names.join(" and "),
                    crate::distro::install(&missing)
                ),
            );
        }
        let tricks =
            match crate::winetricks::choose(runners::which("winetricks"), &self.paths.bin()) {
                Ok(t) => t,
                Err(e) => {
                    return self.error(
                        "Couldn't set up winetricks",
                        format!(
                            "play_killer writes its built-in winetricks to {} and couldn't: {}",
                            self.paths.bin().display(),
                            e
                        ),
                    )
                }
            };
        let (wine, prefix) = match g.runner_kind {
            RunnerKind::Native => return,
            RunnerKind::Wine => (Some(g.runner.clone()), g.prefix.clone()),
            RunnerKind::Proton => {
                if !runners::proton_prefix_ready(&g.prefix) {
                    return self.error(
                        "The prefix isn't set up yet",
                        "Proton creates the game's prefix the first time something runs in it. Start the game or winecfg once, then install runtimes.",
                    );
                }
                (diagnose::proton_wine(&g.runner), g.prefix.join("pfx"))
            }
        };
        let Some(wine) = wine.filter(|w| w.is_file()) else {
            return self.error(
                "No Wine binary found",
                format!(
                    "Couldn't find the wine program of {}. Choose another runner with E on the game.",
                    g.runner.display()
                ),
            );
        };
        let log_path = self
            .paths
            .logs()
            .join(format!("{}-tools.log", library::slug(&g.name)));
        let log = match fs::File::create(&log_path) {
            Ok(l) => l,
            Err(e) => {
                return self.error(
                    "Couldn't create the log",
                    format!("{}: {}", log_path.display(), e),
                )
            }
        };
        let mut cmd = Command::new(&tricks);
        cmd.arg("-q").args(verbs);
        cmd.env("WINEPREFIX", &prefix)
            .env("WINE", &wine)
            .env("WINELOADER", &wine)
            .env("WINETRICKS_LATEST_VERSION_CHECK", "disabled");
        if let Some(bin) = wine.parent() {
            // As protontricks does: Proton's own tools first on PATH, and its DLL folders.
            let mut path = std::ffi::OsString::from(bin.as_os_str());
            if let Some(old) = std::env::var_os("PATH") {
                path.push(":");
                path.push(old);
            }
            cmd.env("PATH", path);
            if let Some(root) = bin.parent() {
                let dlls: Vec<String> = ["lib64/wine", "lib/wine"]
                    .iter()
                    .map(|d| root.join(d))
                    .filter(|d| d.is_dir())
                    .map(|d| d.display().to_string())
                    .collect();
                if g.runner_kind == RunnerKind::Proton && !dlls.is_empty() {
                    cmd.env("WINEDLLPATH", dlls.join(":"));
                }
            }
        }
        if let Some(ws) = wine
            .parent()
            .map(|d| d.join("wineserver"))
            .filter(|p| p.is_file())
        {
            cmd.env("WINESERVER", ws);
        }
        if std::env::var_os("WINEDEBUG").is_none() {
            cmd.env("WINEDEBUG", "fixme-all");
        }
        // Proton's WoW64 mode (PROTON_USE_WOW64=1) is WINEARCH=wow64 for its wine. Games get it
        // when the system has no 32-bit libraries; winetricks runs Proton's wine directly, so
        // it needs the same, or every Wine call fails on the missing /lib/ld-linux.so.2.
        let asks_wow64 = g
            .env
            .iter()
            .any(|e| e.key == "PROTON_USE_WOW64" && e.value == "1")
            || std::env::var_os("PROTON_USE_WOW64").is_some_and(|v| v == "1");
        let wow64 = g.runner_kind == RunnerKind::Proton
            && runners::proton_supports_wow64(&g.runner)
            && (asks_wow64
                || (!diagnose::host_has_lib32()
                    && diagnose::needs_32bit_host(g.runner_kind, &g.runner)));
        if wow64 {
            cmd.env("WINEARCH", "wow64");
        }
        for e in g.env.iter().filter(|e| library::env_key_ok(&e.key)) {
            cmd.env(&e.key, &e.value);
        }
        {
            use std::io::Write;
            let mut l = &log;
            let _ = writeln!(
                l,
                "# play_killer {} — winetricks for {}\n# command: WINEPREFIX={} WINE={}{} {} -q {}\n#",
                env!("CARGO_PKG_VERSION"),
                g.name,
                prefix.display(),
                wine.display(),
                if wow64 { " WINEARCH=wow64" } else { "" },
                tricks.display(),
                verbs.join(" ")
            );
        }
        let Ok(out) = log.try_clone() else { return };
        cmd.stdin(Stdio::null()).stdout(out).stderr(log);
        let label = format!("winetricks ({})", verbs.join(", "));
        self.run_info.insert(
            g.id.clone(),
            RunInfo {
                log: log_path,
                warnings: vec![],
                kind: g.runner_kind,
                prefix: g.prefix.clone(),
                ws: crate::app::wineserver_for(&g),
                direct: true,
                run: Run::Tool {
                    exe: tricks.clone(),
                    args: verbs.join(" "),
                    label: label.clone(),
                },
            },
        );
        self.running.insert(g.id.clone(), Instant::now());
        self.tool_runs.insert(g.id.clone(), label);
        self.toast(
            format!("Installing {} — this can take a while", verbs.join(", ")),
            false,
        );
        let tx = self.tx.clone();
        let id = g.id.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let code = match spawn_tracked(&mut cmd, &id, &tx) {
                Ok(mut c) => c.wait().ok().and_then(|s| s.code()),
                Err(_) => Some(127),
            };
            let _ = tx.send(AppEvent::GameExited {
                id,
                secs: started.elapsed().as_secs(),
                code,
            });
        });
    }

    /// Opens a folder in the desktop's file manager.
    pub fn open_folder(&mut self, dir: &Path) {
        let Some(opener) = runners::which("xdg-open") else {
            return self.error(
                "No file manager opener",
                format!(
                    "xdg-open isn't installed. The folder is:\n\n{}",
                    dir.display()
                ),
            );
        };
        let mut c = Command::new(opener);
        c.arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match c.spawn() {
            Ok(mut child) => {
                thread::spawn(move || child.wait());
                self.toast(format!("Opened {}", dir.display()), false);
            }
            Err(e) => self.error(
                "Couldn't open the folder",
                format!("{}\n\n{}", e, dir.display()),
            ),
        }
    }
}

/// The "Performance & overlay" rows: the three tools, and Gamescope's options when it's on.
fn tool_rows(g: &Game, v: &mut Vec<PageRow>) {
    v.push(PageRow::Section("Performance & overlay"));
    v.extend(crate::tools::Tool::ALL.map(PageRow::Tool));
    if g.tools.gamescope {
        v.push(PageRow::GamescopeArgs);
    }
    v.push(PageRow::MemoryLimit);
    v.push(PageRow::Section("Library & shortcuts"));
    v.extend([
        PageRow::Hide,
        PageRow::DesktopShortcut,
        PageRow::SteamShortcut,
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_loader_dlls_only() {
        let d = std::env::temp_dir().join(format!("pk-loaders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("dinput8.dll")).unwrap(); // a folder, not a DLL
        for f in [
            "Game.exe",
            "WinHTTP.dll",
            "binkw32.dll",
            "version.dll",
            "readme.txt",
        ] {
            fs::write(d.join(f), "").unwrap();
        }
        assert_eq!(detect_loaders(&d), vec!["version", "winhttp"]);
        let _ = fs::remove_dir_all(&d);
    }
}
