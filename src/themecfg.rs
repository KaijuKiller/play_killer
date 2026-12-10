//! The Themes screen (Options › Edit themes): choose a theme, copy one to make a custom
//! theme, and edit a custom theme's colours with a live preview and readability warnings.

use crate::app::{Action, App, ConfirmKind, Modal, Screen, TextTarget};
use crate::theme::{self, Slot};

#[derive(Debug, Clone, PartialEq)]
pub enum ThemeRow {
    Section(String),
    Info(String),
    /// Use this theme.
    Pick(&'static str),
    New,
    OpenFolder,
    Reload,
    /// A colour of the current (custom) theme.
    Color(Slot),
    Rename,
    Delete,
}

impl ThemeRow {
    pub fn selectable(&self) -> bool {
        !matches!(self, ThemeRow::Section(_) | ThemeRow::Info(_))
    }
}

/// Text typed on the Themes screen.
#[derive(Debug, Clone)]
pub enum ThemeText {
    Color(Slot),
    Rename,
}

impl App {
    pub fn themes_dir(&self) -> std::path::PathBuf {
        self.paths.config.join("themes")
    }

    /// Whether the current theme is a custom (editable) one.
    pub fn theme_is_custom(&self) -> bool {
        !theme::is_builtin(self.theme.name)
    }

    pub fn theme_rows(&self) -> Vec<ThemeRow> {
        let mut v = vec![ThemeRow::Section("Themes".into())];
        v.extend(theme::all().iter().map(|t| ThemeRow::Pick(t.name)));
        v.extend([ThemeRow::New, ThemeRow::OpenFolder, ThemeRow::Reload]);
        let name = self.theme.name;
        if self.theme_is_custom() {
            v.push(ThemeRow::Section(format!("Colours of {}", name)));
            v.extend(Slot::ALL.iter().map(|s| ThemeRow::Color(*s)));
            v.extend([ThemeRow::Rename, ThemeRow::Delete]);
        } else {
            v.push(ThemeRow::Info(format!(
                "{} is built in. \"New theme\" makes an editable copy of it.",
                name
            )));
        }
        v.push(ThemeRow::Section("Readability".into()));
        let warnings = theme::contrast_warnings(&theme::source(name));
        if warnings.is_empty() {
            v.push(ThemeRow::Info("No hard-to-read colour pairs found.".into()));
        }
        v.extend(warnings.into_iter().map(ThemeRow::Info));
        v
    }

    pub fn open_themes(&mut self) {
        self.theme_return = self.screen;
        self.modal = None;
        self.screen = Screen::Themes;
        let rows = self.theme_rows();
        self.theme_sel = rows
            .iter()
            .position(|r| *r == ThemeRow::Pick(self.theme.name))
            .unwrap_or(1);
    }

    fn theme_step(&mut self, down: bool) {
        let rows = self.theme_rows();
        let mut i = self.theme_sel;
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
                    self.theme_sel = i;
                    return;
                }
                _ => {}
            }
        }
    }

    fn fix_theme_sel(&mut self) {
        let rows = self.theme_rows();
        self.theme_sel = self.theme_sel.min(rows.len().saturating_sub(1));
        while self.theme_sel > 0 && !rows[self.theme_sel].selectable() {
            self.theme_sel -= 1;
        }
    }

    /// Makes `name` the current theme and remembers it.
    pub fn use_theme(&mut self, name: &str) {
        self.theme = theme::by_name(name);
        self.settings.theme = self.theme.name.to_string();
        self.save_settings();
    }

    pub fn themes_action(&mut self, a: Action) {
        let rows = self.theme_rows();
        let row = rows.get(self.theme_sel).cloned();
        match a {
            Action::Up | Action::BackTab => self.theme_step(false),
            Action::Down | Action::Tab => self.theme_step(true),
            Action::Home => {
                self.theme_sel = rows.iter().position(ThemeRow::selectable).unwrap_or(0)
            }
            Action::End => {
                self.theme_sel = rows.iter().rposition(ThemeRow::selectable).unwrap_or(0)
            }
            Action::PageUp => (0..8).for_each(|_| self.theme_step(false)),
            Action::PageDown => (0..8).for_each(|_| self.theme_step(true)),
            Action::Left | Action::Right => {
                if let Some(ThemeRow::Color(slot)) = row {
                    self.nudge_color(slot, if a == Action::Right { 0.03 } else { -0.03 });
                }
            }
            Action::Select => {
                if let Some(r) = row {
                    self.theme_activate(r);
                }
            }
            Action::Edit => {
                if let Some(ThemeRow::Color(s)) = row {
                    self.theme_text(ThemeText::Color(s));
                }
            }
            Action::Delete => {
                if let Some(ThemeRow::Pick(n)) = row {
                    if theme::is_builtin(n) {
                        self.toast("Built-in themes can't be deleted", true);
                    } else {
                        self.ask_delete_theme(n);
                    }
                } else if row == Some(ThemeRow::Delete) {
                    self.ask_delete_theme(self.theme.name);
                }
            }
            Action::Back | Action::Quit => {
                self.screen = self.theme_return;
                self.modal = Some(Modal::Options);
            }
            Action::Options => self.modal = Some(Modal::Options),
            _ => {}
        }
    }

    /// Clicked row `i`: select it, or press it if it was selected already.
    pub fn theme_click(&mut self, i: usize) {
        let rows = self.theme_rows();
        let Some(r) = rows.get(i).filter(|r| r.selectable()).cloned() else {
            return;
        };
        if self.theme_sel == i {
            self.theme_activate(r);
        } else {
            self.theme_sel = i;
        }
    }

    fn theme_activate(&mut self, row: ThemeRow) {
        match row {
            ThemeRow::Pick(n) => {
                self.use_theme(n);
                self.toast(format!("Theme: {}", n), false);
            }
            ThemeRow::New => {
                let mut t = theme::source(self.theme.name);
                let name = theme::free_name(self.theme.name);
                t.name = Box::leak(name.clone().into_boxed_str());
                if let Err(e) = theme::save(&self.themes_dir(), &t) {
                    return self.error("Couldn't save the theme", e.to_string());
                }
                self.use_theme(&name);
                // jump to its first colour
                self.theme_sel = self
                    .theme_rows()
                    .iter()
                    .position(|r| *r == ThemeRow::Color(Slot::Background))
                    .unwrap_or(0);
                self.toast(
                    format!(
                        "Made {} — change its colours below (Enter types a colour, ←→ lighter/darker)",
                        name
                    ),
                    false,
                );
            }
            ThemeRow::OpenFolder => {
                let dir = self.themes_dir();
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    return self.error("Couldn't create the themes folder", e.to_string());
                }
                self.open_folder(&dir);
            }
            ThemeRow::Reload => {
                let errors = theme::load(&self.themes_dir());
                self.theme = theme::by_name(&self.settings.theme);
                self.fix_theme_sel();
                if errors.is_empty() {
                    self.toast("Theme files read again", false);
                } else {
                    self.error("Some theme files couldn't be read", errors.join("\n"));
                }
            }
            ThemeRow::Color(s) => self.theme_text(ThemeText::Color(s)),
            ThemeRow::Rename => self.theme_text(ThemeText::Rename),
            ThemeRow::Delete => self.ask_delete_theme(self.theme.name),
            ThemeRow::Section(_) | ThemeRow::Info(_) => {}
        }
    }

    fn ask_delete_theme(&mut self, name: &str) {
        self.modal = Some(Modal::Confirm {
            kind: ConfirmKind::DeleteTheme(name.to_string()),
            sel: 1,
        });
    }

    pub fn delete_theme(&mut self, name: &str) {
        if let Err(e) = theme::delete(&self.themes_dir(), name) {
            return self.error("Couldn't delete the theme", e.to_string());
        }
        if self.theme.name == name {
            self.use_theme("entropy");
        }
        self.fix_theme_sel();
        self.toast(format!("Deleted theme {}", name), false);
    }

    fn theme_text(&mut self, t: ThemeText) {
        let src = theme::source(self.theme.name);
        let (title, value) = match &t {
            ThemeText::Color(s) => (
                format!(
                    "{} ({}): #rrggbb, a terminal colour name like red or default, or 0–255",
                    s.key(),
                    s.about()
                ),
                theme::format_color(*s.get(&src)),
            ),
            ThemeText::Rename => (
                "New name (letters, digits, - and _)".to_string(),
                self.theme.name.to_string(),
            ),
        };
        self.modal = Some(Modal::TextEdit {
            title,
            value,
            target: TextTarget::Theme(t),
            secret: false,
        });
    }

    /// Saves an edited custom theme and shows it.
    fn store_theme(&mut self, t: theme::Theme) {
        if let Err(e) = theme::save(&self.themes_dir(), &t) {
            return self.error("Couldn't save the theme", e.to_string());
        }
        self.theme = theme::by_name(t.name);
    }

    fn nudge_color(&mut self, slot: Slot, step: f64) {
        let mut t = theme::source(self.theme.name);
        let c = *slot.get(&t);
        let n = theme::adjust_lightness(c, step);
        if n == c {
            self.toast(
                "This colour is a terminal colour name: press Enter and type a #hex colour to adjust it",
                false,
            );
            return;
        }
        *slot.get_mut(&mut t) = n;
        self.store_theme(t);
    }

    /// Text typed on the Themes screen; returns the modal to show next.
    pub fn theme_text_done(&mut self, t: ThemeText, title: String, value: String) -> Option<Modal> {
        let again = |value: String, t: ThemeText| {
            Some(Modal::TextEdit {
                title: title.clone(),
                value,
                target: TextTarget::Theme(t),
                secret: false,
            })
        };
        match t {
            ThemeText::Color(slot) => {
                let Some(c) = theme::parse_color(&value) else {
                    self.toast(format!("\"{}\" isn't a colour", value.trim()), true);
                    return again(value, ThemeText::Color(slot));
                };
                let mut th = theme::source(self.theme.name);
                *slot.get_mut(&mut th) = c;
                self.store_theme(th);
            }
            ThemeText::Rename => {
                let new = value.trim().to_string();
                let old = self.theme.name;
                if new == old {
                    return None;
                }
                if !theme::valid_name(&new) {
                    self.toast("Use letters, digits, - and _ (up to 32)", true);
                    return again(value, ThemeText::Rename);
                }
                if theme::all()
                    .iter()
                    .any(|t| t.name.eq_ignore_ascii_case(&new))
                {
                    self.toast(format!("There's already a theme called {}", new), true);
                    return again(value, ThemeText::Rename);
                }
                let mut th = theme::source(old);
                th.name = Box::leak(new.clone().into_boxed_str());
                if let Err(e) = theme::save(&self.themes_dir(), &th) {
                    self.error("Couldn't save the theme", e.to_string());
                    return None;
                }
                let _ = theme::delete(&self.themes_dir(), old);
                self.use_theme(&new);
                self.toast(format!("Renamed to {}", new), false);
            }
        }
        None
    }
}
