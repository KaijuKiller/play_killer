//! The Saves screens: every game's saves and backups, and one game's save locations and
//! backups. Backups and restores run in the background.

use crate::app::{App, AppEvent, ConfirmKind, FilePicker, Modal, PickTarget, Screen};
use crate::gamecfg::{GamePick, PageRow};
use crate::library::{self, SaveHow, SaveLoc};
use crate::saves::{self, Backup, Stats};
use std::path::{Path, PathBuf};

/// A game's save locations with their sizes, and its backups (newest first).
#[derive(Debug, Clone, Default)]
pub struct SaveInfo {
    pub locs: Vec<(SaveLoc, Stats)>,
    pub backups: Vec<Backup>,
}

impl SaveInfo {
    pub fn total(&self) -> Stats {
        self.locs.iter().fold(Stats::default(), |a, (_, b)| Stats {
            files: a.files + b.files,
            bytes: a.bytes + b.bytes,
            newest: a.newest.max(b.newest),
        })
    }
}

impl App {
    /// The folder save backups go to.
    pub fn saves_base(&self) -> PathBuf {
        self.settings
            .saves_dir
            .clone()
            .unwrap_or_else(|| self.paths.data.join("saves"))
    }

    pub fn game_backups_dir(&self, id: &str) -> Option<PathBuf> {
        let g = self.library.get(id)?;
        Some(saves::backups_dir(&self.saves_base(), g))
    }

    /// Re-reads a game's save locations and backups.
    pub fn refresh_saves(&mut self, id: &str) {
        let Some(g) = self.library.get(id).cloned() else {
            self.save_info.remove(id);
            return;
        };
        let info = SaveInfo {
            locs: saves::locations(&g)
                .into_iter()
                .map(|l| {
                    let s = saves::stats(&l.path);
                    (l, s)
                })
                .collect(),
            backups: saves::list(&saves::backups_dir(&self.saves_base(), &g)),
        };
        self.save_info.insert(id.to_string(), info);
    }

    /// Opens the Saves screen (every game).
    pub fn open_saves(&mut self) {
        self.top_focus = None;
        self.modal = None;
        let ids: Vec<String> = self.library.games.iter().map(|g| g.id.clone()).collect();
        self.save_info.clear();
        for id in &ids {
            self.refresh_saves(id);
        }
        let back_to = matches!(self.screen, Screen::GameSaves).then(|| self.detail_id.clone());
        self.screen = Screen::Saves;
        let rows = self.page_rows();
        self.page_sel = back_to
            .and_then(|id| {
                rows.iter()
                    .position(|r| *r == PageRow::SaveGame(id.clone()))
            })
            .or_else(|| rows.iter().position(PageRow::selectable))
            .unwrap_or(0);
    }

    /// Games for the Saves screen: the ones with save locations first, by name.
    /// An emulator's entries are listed once (they share their backups): the one without a
    /// game file if there is one, otherwise the first by name.
    fn saves_games(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        let mut games: Vec<&library::Game> = self.library.games.iter().collect();
        games.sort_by_key(|g| (g.rom.is_some(), g.name.to_lowercase()));
        let mut v: Vec<(bool, String, String)> = games
            .into_iter()
            .filter(|g| match saves::shared_set(g) {
                Some(s) if seen.contains(&s.dir) => false,
                Some(s) => {
                    seen.push(s.dir);
                    true
                }
                None => true,
            })
            .map(|g| {
                let has = self
                    .save_info
                    .get(&g.id)
                    .is_some_and(|i| !i.locs.is_empty() || !i.backups.is_empty());
                (!has, self.saves_name(g).to_lowercase(), g.id.clone())
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, _, id)| id).collect()
    }

    /// The entries sharing `g`'s backups (just `g` for most games).
    pub fn sharing<'a>(&'a self, g: &'a library::Game) -> Vec<&'a library::Game> {
        match saves::shared_set(g) {
            Some(s) => self
                .library
                .games
                .iter()
                .filter(|o| saves::shared_set(o).is_some_and(|x| x.dir == s.dir))
                .collect(),
            None => vec![g],
        }
    }

    /// How a game is named on the Saves screen: an emulator by itself, with how many games
    /// share its saves.
    pub fn saves_name(&self, g: &library::Game) -> String {
        match saves::shared_set(g) {
            Some(s) => {
                let n = self.sharing(g).iter().filter(|o| o.rom.is_some()).count();
                if n == 0 {
                    s.name
                } else {
                    format!("{} · {} game{}", s.name, n, if n == 1 { "" } else { "s" })
                }
            }
            None => g.name.clone(),
        }
    }

    pub fn saves_rows(&self) -> Vec<PageRow> {
        let mut v = Vec::new();
        if self.screen == Screen::Saves {
            v.push(PageRow::Section("Backups"));
            v.extend([PageRow::SavesDir, PageRow::SavesKeep, PageRow::BackupAll]);
            v.push(PageRow::Section("Games"));
            let games = self.saves_games();
            if games.is_empty() {
                v.push(PageRow::Info("No games in the library yet.".into()));
            }
            v.extend(games.into_iter().map(PageRow::SaveGame));
            return v;
        }
        let info = self.save_info.get(&self.detail_id);
        v.push(PageRow::Section("Save locations"));
        let n = info.map(|i| i.locs.len()).unwrap_or(0);
        if n == 0 {
            v.push(PageRow::Info(
                "None yet. For Wine/Proton games they're found after you play; or add the folder yourself."
                    .into(),
            ));
        }
        v.extend((0..n).map(PageRow::SaveLoc));
        v.push(PageRow::AddSaveLoc);
        v.push(PageRow::Section("Backups"));
        v.extend([PageRow::BackupNow, PageRow::AutoBackup]);
        let b = info.map(|i| i.backups.len()).unwrap_or(0);
        v.extend((0..b).map(PageRow::Backup));
        v.push(PageRow::OpenBackups);
        v
    }

    fn save_loc(&self, i: usize) -> Option<SaveLoc> {
        self.save_info
            .get(&self.detail_id)?
            .locs
            .get(i)
            .map(|(l, _)| l.clone())
    }

    fn save_backup(&self, i: usize) -> Option<Backup> {
        self.save_info.get(&self.detail_id)?.backups.get(i).cloned()
    }

    pub fn saves_activate(&mut self, row: PageRow) {
        let id = self.detail_id.clone();
        match row {
            PageRow::SaveLoc(i) => {
                let Some(l) = self.save_loc(i) else { return };
                let dir = if l.path.is_file() {
                    l.path.parent().map(Path::to_path_buf).unwrap_or(l.path)
                } else {
                    l.path
                };
                if dir.is_dir() {
                    self.open_folder(&dir);
                } else {
                    self.toast(
                        format!(
                            "{} doesn't exist yet — it's made once you save",
                            dir.display()
                        ),
                        false,
                    );
                }
            }
            PageRow::AddSaveLoc => {
                let start = self
                    .library
                    .get(&id)
                    .and_then(|g| saves::user_roots(g).into_iter().next())
                    .filter(|d| d.is_dir())
                    .or_else(dirs::home_dir)
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::Game(GamePick::SaveLoc(id)),
                    &[],
                    true,
                )));
            }
            PageRow::BackupNow => self.backup_game(&id, "manual", false),
            PageRow::AutoBackup => {
                let Some(g) = self.library.get_mut(&id) else {
                    return;
                };
                g.no_auto_backup = !g.no_auto_backup;
                let on = !g.no_auto_backup;
                self.save_library();
                self.toast(
                    if on {
                        "Saves are backed up after every session"
                    } else {
                        "No automatic backups for this game"
                    },
                    false,
                );
            }
            PageRow::Backup(i) => {
                if let Some(b) = self.save_backup(i) {
                    self.modal = Some(Modal::Confirm {
                        kind: ConfirmKind::RestoreSave {
                            game_id: id,
                            path: b.path,
                            when: library::format_local(b.time),
                        },
                        sel: 0,
                    });
                }
            }
            PageRow::OpenBackups => {
                let Some(dir) = self.game_backups_dir(&id) else {
                    return;
                };
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    return self.error("Couldn't create the backups folder", e.to_string());
                }
                self.open_folder(&dir);
            }
            PageRow::SavesDir => {
                let start = self.saves_base();
                let start = if start.is_dir() {
                    start
                } else {
                    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
                };
                self.modal = Some(Modal::FilePicker(FilePicker::new(
                    start,
                    PickTarget::Game(GamePick::SavesDir),
                    &[],
                    true,
                )));
            }
            PageRow::SavesKeep => self.saves_keep_step(true),
            PageRow::BackupAll => self.backup_all(),
            PageRow::SaveGame(gid) => {
                self.detail_id = gid;
                self.saves_return = Screen::Saves;
                self.open_page(Screen::GameSaves);
            }
            _ => {}
        }
    }

    pub fn saves_delete(&mut self, row: PageRow) {
        let id = self.detail_id.clone();
        match row {
            PageRow::SaveLoc(i) => {
                let Some(l) = self.save_loc(i) else { return };
                let Some(g) = self.library.get_mut(&id) else {
                    return;
                };
                if l.how == SaveHow::Preset {
                    g.saves_hidden.push(l.path.clone());
                } else {
                    g.saves.retain(|s| s.path != l.path);
                }
                self.save_library();
                self.refresh_saves(&id);
                self.fix_page_sel();
                self.toast(
                    format!(
                        "{} isn't backed up any more (its files are untouched)",
                        l.label
                    ),
                    false,
                );
            }
            PageRow::Backup(i) => {
                if let Some(b) = self.save_backup(i) {
                    self.modal = Some(Modal::Confirm {
                        kind: ConfirmKind::DeleteBackup {
                            game_id: id,
                            path: b.path,
                            when: library::format_local(b.time),
                        },
                        sel: 0,
                    });
                }
            }
            _ => {}
        }
    }

    /// Keeps the selection on a row that exists and can be selected.
    fn fix_page_sel(&mut self) {
        let rows = self.page_rows();
        self.page_sel = self.page_sel.min(rows.len().saturating_sub(1));
        while self.page_sel > 0 && !rows[self.page_sel].selectable() {
            self.page_sel -= 1;
        }
        if !rows.get(self.page_sel).is_some_and(PageRow::selectable) {
            self.page_sel = rows.iter().position(PageRow::selectable).unwrap_or(0);
        }
    }

    pub fn saves_keep_step(&mut self, up: bool) {
        let k = self.settings.saves_keep;
        self.settings.saves_keep = if up {
            (k + 1).min(50)
        } else {
            k.saturating_sub(1).max(1)
        };
        self.save_settings();
    }

    /// A folder picked on the Saves screens.
    pub fn saves_pick_done(&mut self, t: GamePick, p: PathBuf) -> Option<Modal> {
        match t {
            GamePick::SaveLoc(id) => {
                let g = self.library.get_mut(&id)?;
                if saves::locations(g).iter().any(|l| l.path == p) {
                    self.toast("That folder is already listed", false);
                    return None;
                }
                g.saves_hidden.retain(|h| *h != p);
                g.saves.push(SaveLoc {
                    label: saves::found_label(&p),
                    path: p.clone(),
                    how: SaveHow::Added,
                });
                self.save_library();
                self.refresh_saves(&id);
                self.toast(format!("Added {}", p.display()), false);
            }
            GamePick::SavesDir => {
                self.settings.saves_dir = (p != self.paths.data.join("saves")).then_some(p.clone());
                self.save_settings();
                for id in self.save_info.keys().cloned().collect::<Vec<_>>() {
                    self.refresh_saves(&id);
                }
                self.toast(
                    format!(
                        "New backups go to {} (earlier ones stay where they are)",
                        p.display()
                    ),
                    false,
                );
            }
            _ => {}
        }
        None
    }

    /// Whether a save job can't start now; says why.
    fn saves_busy(&mut self, id: Option<&str>) -> bool {
        if let Some(l) = &self.save_job {
            let msg = format!("Wait for \"{}\" to finish", l);
            self.toast(msg, true);
            return true;
        }
        // An emulator's entries share their saves: none of them may be running.
        let running = id.and_then(|id| self.library.get(id)).and_then(|g| {
            self.sharing(g)
                .into_iter()
                .find(|o| self.running.contains_key(&o.id))
                .map(|o| o.name.clone())
        });
        if let Some(name) = running {
            self.toast(
                format!("Stop {} first — its saves may change while it runs", name),
                true,
            );
            return true;
        }
        false
    }

    fn save_job_start<F>(&mut self, game_id: Option<String>, label: String, quiet: bool, f: F)
    where
        F: FnOnce() -> anyhow::Result<String> + Send + 'static,
    {
        self.save_job = Some(label);
        self.spawn(move || AppEvent::SavesDone {
            game_id,
            result: f().map_err(|e| format!("{:#}", e)),
            quiet,
        });
    }

    /// Backs up a game's saves in the background (`kind` "manual" or "auto").
    pub fn backup_game(&mut self, id: &str, kind: &'static str, quiet: bool) {
        if self.saves_busy(Some(id)) {
            return;
        }
        let Some(g) = self.library.get(id).cloned() else {
            return;
        };
        let dir = saves::backups_dir(&self.saves_base(), &g);
        let keep = self.settings.saves_keep;
        let whose = saves::shared_set(&g)
            .map(|s| s.name)
            .unwrap_or_else(|| g.name.clone());
        self.save_job_start(
            Some(id.to_string()),
            format!("Backing up {}", g.name),
            quiet,
            move || {
                let b = saves::backup(&g, &dir, kind)?;
                if kind == "auto" {
                    saves::prune(&dir, keep);
                }
                Ok(format!(
                    "Backed up {}'s saves ({})",
                    whose,
                    crate::downloads::human_size(b.bytes)
                ))
            },
        );
    }

    /// Backs up every game that has saves.
    pub fn backup_all(&mut self) {
        if self.saves_busy(None) {
            return;
        }
        let base = self.saves_base();
        // Running games, and every entry sharing saves with one.
        let running: Vec<String> = self
            .library
            .games
            .iter()
            .filter(|g| self.running.contains_key(&g.id))
            .flat_map(|g| self.sharing(g).into_iter().map(|o| o.id.clone()))
            .collect();
        // One backup per set of folders (an emulator's entries usually have the same ones).
        let mut seen: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        let games: Vec<library::Game> = self
            .library
            .games
            .iter()
            .filter(|g| {
                let locs: Vec<PathBuf> = saves::locations(g).into_iter().map(|l| l.path).collect();
                let key = (saves::backups_dir(&base, g), locs);
                if key.1.is_empty() || seen.contains(&key) {
                    return false;
                }
                seen.push(key);
                true
            })
            .cloned()
            .collect();
        if games.is_empty() {
            return self.toast("No game has save locations yet", false);
        }
        self.save_job_start(None, "Backing up all games".into(), false, move || {
            let (mut done, mut skipped, mut bytes) = (0, Vec::new(), 0);
            for g in &games {
                if running.contains(&g.id) {
                    skipped.push(format!("{} (running)", g.name));
                    continue;
                }
                match saves::backup(g, &saves::backups_dir(&base, g), "manual") {
                    Ok(b) => {
                        done += 1;
                        bytes += b.bytes;
                    }
                    Err(_) => skipped.push(g.name.clone()),
                }
            }
            let mut msg = format!(
                "Backed up {} game{} ({})",
                done,
                if done == 1 { "" } else { "s" },
                crate::downloads::human_size(bytes)
            );
            if !skipped.is_empty() {
                msg += &format!("; skipped {}", skipped.join(", "));
            }
            Ok(msg)
        });
    }

    pub fn restore_save(&mut self, id: &str, path: PathBuf) {
        if self.saves_busy(Some(id)) {
            return;
        }
        let Some(g) = self.library.get(id).cloned() else {
            return;
        };
        let dir = saves::backups_dir(&self.saves_base(), &g);
        self.save_job_start(
            Some(id.to_string()),
            format!("Restoring {}", g.name),
            false,
            move || {
                let safety = saves::restore(&g, &dir, &path)?;
                Ok(match safety {
                    Some(_) => format!(
                        "Restored {}'s saves (what was there is in a \"before a restore\" backup)",
                        g.name
                    ),
                    None => format!("Restored {}'s saves", g.name),
                })
            },
        );
    }

    pub fn delete_backup(&mut self, id: &str, path: &Path) {
        match std::fs::remove_file(path) {
            Ok(()) => self.toast("Backup deleted", false),
            Err(e) => self.error("Couldn't delete the backup", e.to_string()),
        }
        self.refresh_saves(id);
        self.fix_page_sel();
    }

    pub fn saves_done(
        &mut self,
        game_id: Option<String>,
        result: Result<String, String>,
        quiet: bool,
    ) {
        self.save_job = None;
        match &game_id {
            Some(id) => self.refresh_saves(id),
            None => {
                for id in self
                    .library
                    .games
                    .iter()
                    .map(|g| g.id.clone())
                    .collect::<Vec<_>>()
                {
                    self.refresh_saves(&id);
                }
            }
        }
        if matches!(self.screen, Screen::Saves | Screen::GameSaves) {
            self.fix_page_sel();
        }
        match result {
            // Automatic backups stay quiet when they work; the Saves page shows them.
            Ok(_) if quiet => {}
            Ok(msg) => self.toast(msg, false),
            Err(e) if quiet => self.toast(format!("Automatic save backup failed: {}", e), true),
            Err(e) => self.error("Saves", e),
        }
    }

    /// Save folders found after a session: add the new ones to the game.
    pub fn saves_found(&mut self, game_id: String, dirs: Vec<PathBuf>) {
        let Some(g) = self.library.get_mut(&game_id) else {
            return;
        };
        let known: Vec<PathBuf> = saves::locations(g).into_iter().map(|l| l.path).collect();
        let new: Vec<PathBuf> = dirs
            .into_iter()
            .filter(|d| {
                !g.saves_hidden.contains(d)
                    && !known.iter().any(|k| d.starts_with(k) || k.starts_with(d))
            })
            .collect();
        if new.is_empty() {
            return;
        }
        for d in &new {
            g.saves.push(SaveLoc {
                label: saves::found_label(d),
                path: d.clone(),
                how: SaveHow::Found,
            });
        }
        let name = g.name.clone();
        self.save_library();
        self.refresh_saves(&game_id);
        let labels: Vec<String> = new.iter().map(|d| saves::found_label(d)).collect();
        self.toast(
            format!(
                "Found {}'s saves ({}) — see Saves on its page",
                name,
                labels.join(", ")
            ),
            false,
        );
    }

    /// After a session: back up the game's saves if it wants that.
    pub fn auto_backup(&mut self, id: &str) {
        let Some(g) = self.library.get(id) else {
            return;
        };
        if g.no_auto_backup || self.save_job.is_some() {
            return;
        }
        if saves::stats_all(&saves::locations(g)).files == 0 {
            return;
        }
        self.backup_game(id, "auto", true);
    }
}

/// A short summary of a game's saves for the Saves screen.
/// `long` adds when the saves last changed.
pub fn summary(info: Option<&SaveInfo>, long: bool) -> String {
    let Some(i) = info else {
        return String::new();
    };
    if i.locs.is_empty() && i.backups.is_empty() {
        return "no save locations yet".into();
    }
    let t = i.total();
    let mut parts = vec![format!(
        "{} location{} · {}",
        i.locs.len(),
        if i.locs.len() == 1 { "" } else { "s" },
        crate::downloads::human_size(t.bytes)
    )];
    if let Some(n) = t.newest.filter(|_| long) {
        parts.push(format!("changed {}", library::format_local(n)));
    }
    parts.push(match i.backups.first() {
        Some(b) => format!("last backup {}", library::format_local(b.time)),
        None => "never backed up".into(),
    });
    parts.join(" · ")
}
