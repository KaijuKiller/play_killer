//! Rendering. Every clickable element registers a `Hit` so the mouse works everywhere.

use crate::app::*;
use crate::config::DisplayStyle;
use crate::controls::{self, Bind, KEY_SLOTS};
use crate::downloads::{self, Job, Stage, SOURCES};
use crate::gamecfg::{self, PageRow};
use crate::images::Placement;
use crate::library;
use crate::sgdb::ImageKind;
use crate::theme::{options_red, Theme};
use ratatui::layout::{Alignment, Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Gauge, Paragraph, Wrap};
use ratatui::Frame;
use std::path::PathBuf;

const BOLD: Modifier = Modifier::BOLD;

pub fn header_height(app: &App) -> u16 {
    if app.tenfoot() {
        3
    } else {
        1
    }
}

pub fn draw(f: &mut Frame, app: &mut App) {
    app.hits.clear();
    app.placements.clear();
    app.modal_hits_from = usize::MAX;
    let area = f.area();
    let t = app.theme;
    rw(f, Block::new().style(Style::new().bg(t.bg).fg(t.fg)), area);
    let occ = app.modal.as_ref().map(|m| modal_rect(app, m, area));
    app.occluder = occ;

    let [header, body, footer] = Layout::vertical([
        Constraint::Length(header_height(app)),
        Constraint::Min(3),
        Constraint::Length(2),
    ])
    .areas(area);

    draw_header(f, app, header);
    match app.screen {
        Screen::Library => draw_library(f, app, body),
        Screen::Details => draw_details(f, app, body),
        Screen::Form => draw_form(f, app, body),
        Screen::Proton => draw_proton(f, app, body),
        Screen::Covers => draw_covers(f, app, body),
        Screen::Controls => draw_controls(f, app, body),
        Screen::GameOpts | Screen::Mods | Screen::Saves | Screen::GameSaves => {
            draw_game_page(f, app, body)
        }
        Screen::Themes => draw_themes(f, app, body),
    }
    draw_footer(f, app, footer);

    if app.modal.is_some() {
        app.modal_hits_from = app.hits.len();
        draw_modal(f, app, area);
    }
    if app.theme.name == "no-color" {
        no_color_pass(f.buffer_mut(), &app.theme);
    }
}

/// The `no-color` theme: turn its marker colours into plain text, bold and reverse video.
fn no_color_pass(buf: &mut ratatui::buffer::Buffer, t: &Theme) {
    for cell in buf.content.iter_mut() {
        let mut m = cell.modifier;
        if cell.bg != Color::Reset {
            m |= Modifier::REVERSED;
        }
        if cell.fg == t.accent || cell.fg == t.bright || cell.fg == t.white || cell.fg == t.ok {
            m |= Modifier::BOLD;
        }
        if cell.fg == t.line {
            m |= Modifier::DIM;
        }
        cell.modifier = m;
        cell.fg = Color::Reset;
        cell.bg = Color::Reset;
    }
}

// ------------------------------------------------------------------ small helpers

fn fill(f: &mut Frame, rect: Rect, style: Style) {
    rw(f, Clear, rect);
    rw(f, Block::new().style(style), rect);
}

/// A square-bordered panel with its title as a section header.
fn panel<'a>(t: &Theme, title: String) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::new().fg(t.border))
        .title(Span::styled(
            title.to_uppercase(),
            Style::new().bg(t.dark).fg(t.white).add_modifier(BOLD),
        ))
        .style(Style::new().bg(t.bg).fg(t.fg))
}

/// A full-width section header row: bold label on the dark tint, an optional note on the right.
fn section(f: &mut Frame, rect: Rect, label: &str, right: &str, style: Style, t: &Theme) {
    fill(f, rect, style);
    let rw_ = right.chars().count() as u16;
    rw(
        f,
        Paragraph::new(Span::styled(
            truncate(label, rect.width.saturating_sub(rw_ + 2) as usize),
            style.add_modifier(BOLD),
        )),
        Rect::new(rect.x + 1, rect.y, rect.width.saturating_sub(1), 1),
    );
    if rw_ > 0 && rw_ + 3 < rect.width {
        rw(
            f,
            Paragraph::new(Span::styled(
                right.to_string(),
                style.fg(if style.bg == Some(t.dark) {
                    t.dim
                } else {
                    t.accent_fg
                }),
            )),
            Rect::new(rect.right() - rw_ - 1, rect.y, rw_, 1),
        );
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// The on-screen keyboard: four rows of character keys and a row of wide keys.
fn draw_osk(f: &mut Frame, t: &Theme, area: Rect, o: crate::osk::Osk) {
    use crate::osk::{Special, COLS};
    let key_style = |on: bool| {
        if on {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else {
            Style::new().bg(t.dark).fg(t.fg)
        }
    };
    let w = (area.width / COLS as u16).max(3);
    for r in 0..4 {
        let y = area.y + r as u16 * 2;
        for c in 0..COLS {
            let Some(ch) = o.key(r, c) else { continue };
            let x = area.x + c as u16 * w;
            let cell = Rect::new(x, y, w.saturating_sub(1), 1);
            rw(
                f,
                Paragraph::new(ch.to_string())
                    .alignment(Alignment::Center)
                    .style(key_style(o.row == r && o.col == c)),
                cell,
            );
        }
    }
    let n = Special::ALL.len() as u16;
    let sw = area.width / n;
    for (i, s) in Special::ALL.iter().enumerate() {
        let on = o.row == 4 && o.col == i;
        let mut style = key_style(on);
        if *s == Special::Shift && o.shift && !on {
            style = style.fg(t.accent).add_modifier(BOLD);
        }
        rw(
            f,
            Paragraph::new(s.label())
                .alignment(Alignment::Center)
                .style(style),
            Rect::new(area.x + i as u16 * sw, area.y + 8, sw.saturating_sub(1), 1),
        );
    }
}

fn truncate_left(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else if max <= 1 {
        "…".into()
    } else {
        let tail: String = s.chars().skip(n - (max - 1)).collect();
        format!("…{}", tail)
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else if max <= 1 {
        "…".into()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

/// A bordered rectangular button with its label centred.
fn button_block(f: &mut Frame, rect: Rect, label: &str, style: Style, focused: bool, t: &Theme) {
    let border = if focused {
        Style::new().fg(t.fg).add_modifier(BOLD)
    } else {
        Style::new().fg(t.border)
    };
    let block = Block::bordered()
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(border)
        .style(style);
    let inner = block.inner(rect);
    rw(f, block, rect);
    if inner.height == 0 {
        return;
    }
    let y = inner.y + (inner.height - 1) / 2;
    rw(
        f,
        Paragraph::new(Span::styled(label.to_string(), style)).alignment(Alignment::Center),
        Rect::new(inner.x, y, inner.width, 1),
    );
}

// ------------------------------------------------------------------ pictures

/// Draws an image: inline via imgcat when supported, else ASCII art, else a generated placeholder.
fn draw_picture(
    f: &mut Frame,
    app: &mut App,
    rect: Rect,
    path: Option<PathBuf>,
    title: &str,
    boxed: bool,
) {
    if rect.width < 2 || rect.height < 1 {
        return;
    }
    let t = app.theme;
    // Image cells always use the plain background so selection changes never repaint over an image.
    fill(f, rect, Style::new().bg(t.bg));
    if let Some(p) = path.filter(|p| p.is_file()) {
        let occluded = app.occluder.map(|o| o.intersects(rect)).unwrap_or(false);
        if app.images.is_inline()
            && !occluded
            && app.images.prepare_inline(&p, rect.width, rect.height)
        {
            app.placements.push(Placement { rect, path: p });
            return;
        }
        if let Some(lines) = app.images.ascii(&p, rect.width, rect.height) {
            rw(f, Paragraph::new(lines).style(Style::new().bg(t.bg)), rect);
            return;
        }
    }
    let art = placeholder_art(title, rect.width, rect.height, &t, boxed);
    rw(f, Paragraph::new(art).style(Style::new().bg(t.bg)), rect);
}

/// ASCII-art placeholder: a framed box with the game's initials (and a gamepad on boxes).
fn placeholder_art(name: &str, w: u16, h: u16, t: &Theme, boxed: bool) -> Vec<Line<'static>> {
    let (w, h) = (w as usize, h as usize);
    let ini = library::initials(name);
    let accent = Style::new().fg(t.accent).add_modifier(BOLD);
    let border = Style::new().fg(t.border);
    if w < 4 || h < 3 {
        return vec![Line::from(Span::styled(
            format!("{:^w$}", ini, w = w),
            accent,
        ))];
    }
    let iw = w - 2;
    let mut rows: Vec<(String, Style)> = vec![(String::new(), Style::new()); h - 2];
    let center = |s: &str| format!("{:^iw$}", truncate(s, iw), iw = iw);
    let mid = (h - 2) / 2;
    if boxed && h >= 10 && iw >= 11 {
        let pad = [" _______ ", "/ o   + \\", "\\_______/"];
        let top = mid.saturating_sub(4);
        for (k, l) in pad.iter().enumerate() {
            if top + k < rows.len() {
                rows[top + k] = (center(l), Style::new().fg(t.dim));
            }
        }
        rows[mid] = (center(&ini), accent);
        // wrap the name under the initials
        let mut line = String::new();
        let mut r = mid + 2;
        for word in name.split_whitespace() {
            if !line.is_empty()
                && line.chars().count() + 1 + word.chars().count() > iw.saturating_sub(2)
            {
                if r < rows.len() {
                    rows[r] = (center(&line), Style::new().fg(t.fg));
                }
                r += 1;
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() && r < rows.len() {
            rows[r] = (center(&line), Style::new().fg(t.fg));
        }
    } else {
        rows[mid] = (center(&ini), accent);
    }
    let mut out = Vec::with_capacity(h);
    out.push(Line::from(Span::styled(
        format!("+{}+", "-".repeat(iw)),
        border,
    )));
    for (s, st) in rows {
        let s = if s.is_empty() { " ".repeat(iw) } else { s };
        out.push(Line::from(vec![
            Span::styled("|", border),
            Span::styled(s, st),
            Span::styled("|", border),
        ]));
    }
    out.push(Line::from(Span::styled(
        format!("+{}+", "-".repeat(iw)),
        border,
    )));
    out
}

// ------------------------------------------------------------------ header & footer

fn top_label(app: &App, h: Hit) -> String {
    match h {
        Hit::TopSearch => {
            if app.searching {
                format!(" Search: {}▏ ", app.filter)
            } else if !app.filter.is_empty() {
                format!(" Search: {} ", app.filter)
            } else {
                " / Search ".into()
            }
        }
        Hit::TopAdd => " + Add Game ".into(),
        Hit::TopProton => " ↓ Proton ".into(),
        Hit::TopSaves => " ▣ Saves ".into(),
        Hit::TopOptions => " ⚙ Options ".into(),
        _ => String::new(),
    }
}

fn draw_header(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    rw(f, Block::new().style(Style::new().bg(t.dark)), area);
    let mid_y = area.y + area.height / 2;
    let mut x = area.x;

    // program badge
    let badge = if ten {
        "  play_killer  "
    } else {
        " play_killer "
    };
    let bw = badge.chars().count() as u16;
    let badge_style = Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD);
    fill(f, Rect::new(x, area.y, bw, area.height), badge_style);
    rw(
        f,
        Paragraph::new(Span::styled(badge, badge_style)),
        Rect::new(x, mid_y, bw, 1),
    );
    x += bw;

    if app.screen == Screen::Library && !ten {
        // show / hide the side menu
        let label = if app.settings.sidebar {
            " ◂ "
        } else {
            " ☰ "
        };
        let r = Rect::new(x, area.y, 3, area.height);
        rw(
            f,
            Paragraph::new(Span::styled(label, Style::new().bg(t.mid).fg(t.white))),
            r,
        );
        app.hits.push((r, Hit::SideToggle));
        x += 3;
    }
    if app.screen != Screen::Library {
        let label = if ten { "  ◀ BACK  " } else { " ◀ Back " };
        let w = label.chars().count() as u16;
        let r = Rect::new(x, area.y, w, area.height);
        let st = Style::new().bg(t.mid).fg(t.white).add_modifier(BOLD);
        fill(f, r, st);
        rw(
            f,
            Paragraph::new(Span::styled(label, st)),
            Rect::new(x, mid_y, w, 1),
        );
        app.hits.push((r, Hit::Back));
        x += w;
    }

    // where you are, then a dim note
    let (ctx, note): (String, String) = match app.screen {
        Screen::Library => {
            let n = app.visible().len();
            (
                app.shelf.label(),
                if app.filter.is_empty() {
                    format!("{} game{}", n, if n == 1 { "" } else { "s" })
                } else {
                    format!("{} match \"{}\"", n, app.filter)
                },
            )
        }
        Screen::Details => (
            "Game".into(),
            app.detail_game()
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        ),
        Screen::Form => (
            if app.form.editing.is_some() {
                "Edit game".into()
            } else {
                "Add game".into()
            },
            String::new(),
        ),
        Screen::Proton => ("Wine & Proton".into(), String::new()),
        Screen::Covers => ("Customize cover".into(), String::new()),
        Screen::Controls => ("Options › Controls".into(), String::new()),
        Screen::GameOpts => (
            app.detail_game()
                .map(|g| format!("{} options", gamecfg::runner_word(g.runner_kind)))
                .unwrap_or_default(),
            app.detail_game()
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        ),
        Screen::Mods => (
            "Mods".into(),
            app.detail_game()
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        ),
        Screen::Saves => ("Saves".into(), "every game's saves and backups".into()),
        Screen::Themes => ("Themes".into(), format!("current: {}", app.theme.name)),
        Screen::GameSaves => (
            "Saves".into(),
            app.detail_game()
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        ),
    };
    let mut spans = vec![
        Span::styled(
            format!(" {} ", ctx),
            Style::new().fg(t.white).add_modifier(BOLD),
        ),
        Span::styled("│", Style::new().fg(t.accent)),
    ];
    if !note.is_empty() {
        spans.push(Span::styled(format!(" {}", note), Style::new().fg(t.dim)));
    }
    if !app.running.is_empty() {
        spans.push(Span::styled(
            format!("  ● {} running", app.running.len()),
            Style::new().fg(t.bright),
        ));
    }
    let title_line = Line::from(spans);
    let tw = title_line.width() as u16;
    rw(
        f,
        Paragraph::new(title_line),
        Rect::new(x, mid_y, tw.min(area.right().saturating_sub(x)), 1),
    );

    // Right-aligned buttons; Options (red, with a gear) is always the top-right one.
    let btns = app.top_buttons();
    let labels: Vec<String> = btns.iter().map(|h| top_label(app, *h)).collect();
    let extra = if ten { 2 } else { 0 };
    let total: u16 = labels
        .iter()
        .map(|l| Span::raw(l.as_str()).width() as u16 + extra + 1)
        .sum();
    let mut bx = area.right().saturating_sub(total).max(x + tw + 1);
    for (i, (h, label)) in btns.iter().zip(labels).enumerate() {
        let focused =
            app.screen == Screen::Library && app.top_focus == Some(i) && app.modal.is_none();
        let base = match h {
            Hit::TopOptions => Style::new()
                .bg(options_red())
                .fg(Color::White)
                .add_modifier(BOLD),
            Hit::TopSearch if app.searching => Style::new().bg(t.mid).fg(t.white),
            _ => Style::new().bg(t.dark).fg(t.fg),
        };
        let style = if focused {
            if *h == Hit::TopOptions {
                Style::new()
                    .bg(Color::White)
                    .fg(options_red())
                    .add_modifier(BOLD)
            } else {
                Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
            }
        } else {
            base
        };
        let w = Span::raw(label.as_str()).width() as u16 + extra;
        if bx + w > area.right() {
            break;
        }
        let r = Rect::new(bx, area.y, w, area.height);
        if ten {
            button_block(f, r, label.trim(), style, focused, &t);
        } else {
            rw(f, Paragraph::new(Span::styled(label, style)), r);
        }
        app.hits.push((r, *h));
        bx += w + 1;
    }
}

/// Status bar (an `[a] [b] [c]` line on the dark tint) and the key-hint line.
fn draw_footer(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let [status, hint_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
    rw(f, Block::new().style(Style::new().bg(t.dark)), status);
    rw(f, Block::new().style(Style::new().bg(t.bg)), hint_area);
    let br = |v: &mut Vec<Span<'static>>, inner: Vec<Span<'static>>| {
        v.push(Span::styled("[", Style::new().fg(t.accent)));
        v.extend(inner);
        v.push(Span::styled("] ", Style::new().fg(t.accent)));
    };
    let mut st: Vec<Span<'static>> = vec![Span::raw(" ")];
    let games = app.library.games.len();
    br(
        &mut st,
        vec![Span::styled(
            format!("{} game{}", games, if games == 1 { "" } else { "s" }),
            Style::new().fg(t.fg),
        )],
    );
    if app.screen == Screen::Library {
        let vis = app.visible().len();
        br(
            &mut st,
            vec![
                Span::styled(
                    app.shelf.label(),
                    Style::new().fg(t.white).add_modifier(BOLD),
                ),
                Span::styled(
                    format!(" {}/{}", (app.sel + 1).min(vis), vis),
                    Style::new().fg(t.dim),
                ),
            ],
        );
    }
    if !app.running.is_empty() {
        br(
            &mut st,
            vec![Span::styled(
                format!("● {} running", app.running.len()),
                Style::new().fg(t.ok),
            )],
        );
    }
    if let Some((msg, _, err)) = &app.toast {
        br(
            &mut st,
            vec![Span::styled(
                msg.clone(),
                if *err {
                    Style::new().fg(t.bright).add_modifier(BOLD)
                } else {
                    Style::new().fg(t.white)
                },
            )],
        );
    }
    rw(f, Paragraph::new(Line::from(st)), status);
    let area = hint_area;
    let ten = app.tenfoot();
    let hints: Vec<(&str, &str)> = match (&app.modal, app.screen) {
        (Some(Modal::Options), _) => {
            if ten {
                vec![("(A)/◀▶", "Change"), ("(B)", "Close")]
            } else {
                vec![("↑↓", "Move"), ("←→/Enter", "Change"), ("Esc", "Close")]
            }
        }
        (Some(Modal::FilePicker(fp)), _) => {
            let mut v = vec![
                ("↑↓", "Move"),
                ("Enter", "Open/Choose"),
                ("←/Bksp", "Up a folder"),
                ("~", "Home"),
                ("Esc", "Cancel"),
            ];
            if fp.dirs_only {
                v.insert(2, (".", "Use this folder"));
            }
            v
        }
        (Some(Modal::TextEdit { .. }), _) if app.osk.is_some() => vec![
            ("(A)", "Type"),
            ("(B)", "Delete"),
            ("(X)", "Space"),
            ("(Y)", "Shift"),
            ("Start", "Done"),
        ],
        (Some(Modal::TextEdit { .. }), _) => {
            vec![("Enter", "OK"), ("Ctrl+U", "Clear"), ("Esc", "Cancel")]
        }
        (Some(Modal::OutPick { .. }), _) => vec![
            ("type", "Filter"),
            ("↑↓", "Move"),
            ("Tab/(X)", "Add to combo"),
            ("Enter", "Apply"),
            ("Esc", "Cancel"),
        ],
        (Some(Modal::PresetPick { .. }), _) => vec![
            ("↑↓", "Move"),
            ("Enter", "Load"),
            ("X/Del", "Delete"),
            ("Esc", "Cancel"),
        ],
        (Some(Modal::Categories { pick: Some(_), .. }), _) => vec![
            ("Enter", "Tick"),
            ("E", "Rename"),
            ("X", "Delete"),
            ("[ ]", "Move"),
            ("Esc", "Done"),
        ],
        (Some(Modal::Categories { .. }), _) => vec![
            ("Enter/E", "Rename"),
            ("X", "Delete"),
            ("[ ]", "Move"),
            ("Esc", "Back"),
        ],
        (Some(Modal::AppPick { .. }), _) => {
            vec![("↑↓", "Move"), ("Enter", "Pick"), ("Esc", "Cancel")]
        }
        (Some(Modal::RomScan { .. }), _) => vec![
            ("↑↓", "Move"),
            ("Enter/Space", "Tick"),
            ("A", "All/none"),
            ("Esc", "Cancel"),
        ],
        (Some(Modal::Runtimes { .. }), _) => {
            vec![("↑↓", "Move"), ("Enter/Space", "Tick"), ("Esc", "Cancel")]
        }
        (Some(_), _) => vec![("←→", "Choose"), ("Enter", "Confirm"), ("Esc", "Cancel")],
        (None, Screen::Library) if !ten && app.side_focus && app.sidebar_shown() => vec![
            ("↑↓", "Move"),
            ("Enter", "Open / fold"),
            ("←", "Fold"),
            ("→", "Grid"),
            ("[ ]", "Category"),
            ("F3", "Hide menu"),
            ("O", "Options"),
            ("Q", "Quit"),
        ],
        (None, Screen::Library) if ten => vec![
            ("(A)", "Open"),
            ("(LB)/(RB)", "Category"),
            ("(X)", "Edit"),
            ("(Y)", "Proton"),
            ("(Start)", "Options"),
            ("(Back)", "Desktop UI"),
        ],
        (None, Screen::Library) => vec![
            ("←↑↓→", "Move"),
            ("Enter", "Open"),
            ("A", "Add"),
            ("/", "Search"),
            ("E", "Edit"),
            ("[ ]", "Category"),
            ("F3", "Side menu"),
            ("O", "Options"),
            ("P", "Proton"),
            ("F2", "10-foot UI"),
            ("Q", "Quit"),
        ],
        (None, Screen::Details) if ten => vec![
            ("(A)", "Select"),
            ("(B)", "Back"),
            ("(X)", "Edit"),
            ("(LB)/(RB)", "Options/Mods"),
            ("(Back)", "Desktop UI"),
        ],
        (None, Screen::Details) => vec![
            ("↑↓←→", "Buttons"),
            ("Enter", "Press"),
            ("E", "Edit"),
            ("[ ]", "Options/Mods"),
            ("C", "Cover"),
            ("Esc", "Back"),
            ("F2", "10-foot UI"),
        ],
        (None, Screen::Form) => vec![
            ("↑↓/Tab", "Field"),
            ("Enter", "Browse/Activate"),
            ("←→", "Change"),
            ("Ctrl+U", "Clear"),
            ("Esc", "Cancel"),
        ],
        (None, Screen::Proton) if app.proton.tab == INSTALLED_TAB && ten => {
            vec![("(LB)/(RB)", "Tab"), ("(A)/(X)", "Remove"), ("(B)", "Back")]
        }
        (None, Screen::Proton) if app.proton.tab == INSTALLED_TAB => vec![
            ("←→", "Tab"),
            ("↑↓", "Move"),
            ("Enter/X/Del", "Remove"),
            ("R", "Rescan"),
            ("Esc", "Back"),
        ],
        (None, Screen::Proton) if ten => vec![
            ("(LB)/(RB)", "Source"),
            ("(A)", "Download"),
            ("(X)", "Delete"),
            ("(B)", "Back"),
        ],
        (None, Screen::Proton) => vec![
            ("←→", "Source"),
            ("↑↓", "Move"),
            ("Enter", "Download"),
            ("X", "Delete"),
            ("R", "Refresh"),
            ("Esc", "Back"),
        ],
        (None, Screen::Controls) if app.ctl_tab == 1 && ten => vec![
            ("(A)", "Change"),
            ("(X)", "Clear"),
            ("(LB)/(RB)", "Menu tab"),
            ("(B)", "Back"),
        ],
        (None, Screen::Controls) if app.ctl_tab == 1 => vec![
            ("↑↓←→", "Move"),
            ("Enter", "Change / pick output"),
            ("Del", "Clear"),
            ("Tab", "Section"),
            ("[ ]", "Menu tab"),
            ("Esc", "Back"),
        ],
        (None, Screen::Controls) if app.capture.is_some() => vec![("Esc / click", "Cancel")],
        (None, Screen::Controls) if ten => vec![
            ("(A)", "Rebind / change"),
            ("(X)", "Clear"),
            ("(LB)/(RB)", "Section"),
            ("(B)", "Back"),
        ],
        (None, Screen::Controls) => vec![
            ("↑↓←→", "Move"),
            ("Enter/click", "Rebind"),
            ("Del/right-click", "Clear"),
            ("Tab", "Section"),
            ("←→", "Adjust setting"),
            ("Esc", "Back"),
        ],
        (None, Screen::Themes) if ten => vec![
            ("(A)", "Select"),
            ("◀▶", "Lighter/darker"),
            ("(X)", "Delete"),
            ("(B)", "Back"),
        ],
        (None, Screen::Themes) => vec![
            ("↑↓", "Move"),
            ("Enter", "Use/Edit"),
            ("←→", "Lighter/darker"),
            ("Del", "Delete theme"),
            ("Esc", "Back"),
        ],
        (None, Screen::Saves) if ten => vec![("(A)", "Select"), ("◀▶", "Change"), ("(B)", "Back")],
        (None, Screen::Saves) => vec![
            ("↑↓", "Move"),
            ("Enter", "Select"),
            ("←→", "Change"),
            ("Esc", "Back"),
        ],
        (None, Screen::GameSaves) if ten => vec![
            ("(A)", "Select"),
            ("(X)", "Restore/Delete"),
            ("(LB)/(RB)", "Options/Mods/Saves"),
            ("(B)", "Back"),
        ],
        (None, Screen::GameSaves) => vec![
            ("↑↓", "Move"),
            ("Enter", "Select"),
            ("E", "More"),
            ("Del/X", "Remove/Delete"),
            ("[ ]", "Options/Mods/Saves"),
            ("Esc", "Back"),
        ],
        (None, Screen::GameOpts | Screen::Mods) if ten => vec![
            ("(A)", "Select"),
            ("(X)", "Edit/Remove"),
            ("(LB)/(RB)", "Options/Mods/Saves"),
            ("(B)", "Back"),
        ],
        (None, Screen::GameOpts | Screen::Mods) => vec![
            ("↑↓", "Move"),
            ("Enter", "Select"),
            ("E", "Edit/Remove"),
            ("Del/X", "Remove"),
            ("←→", "DLL mode"),
            ("[ ]", "Options/Mods/Saves"),
            ("Esc", "Back"),
        ],
        (None, Screen::Covers) => vec![
            ("↑↓", "Move"),
            ("Enter", "Choose"),
            ("Tab", "Covers/Icons"),
            ("/", "Search"),
            ("Esc", "Back"),
        ],
    };
    let place = match (&app.modal, app.screen) {
        (Some(Modal::Options), _) => "options",
        (Some(_), _) => "dialog",
        (None, Screen::Library) if app.side_focus && app.sidebar_shown() => "side menu",
        (None, Screen::Library) => "library",
        (None, Screen::Details) => "game",
        (None, Screen::Form) => "edit",
        (None, Screen::Proton) => "proton",
        (None, Screen::Covers) => "cover",
        (None, Screen::Controls) => "controls",
        (None, Screen::GameOpts) => "options",
        (None, Screen::Mods) => "mods",
        (None, Screen::Saves | Screen::GameSaves) => "saves",
        (None, Screen::Themes) => "themes",
    };
    let mut spans = vec![Span::styled(
        format!("[{}] ", place),
        Style::new().fg(t.accent),
    )];
    for (n, (k, d)) in hints.into_iter().enumerate() {
        if n > 0 {
            spans.push(Span::styled(" · ", Style::new().fg(t.line)));
        }
        spans.push(Span::styled(k, Style::new().fg(t.fg)));
        spans.push(Span::styled(format!(" {}", d), Style::new().fg(t.dim)));
    }
    rw(f, Paragraph::new(Line::from(spans)), area);
}

// ------------------------------------------------------------------ library grid

fn tile_size(app: &App) -> (u16, u16) {
    match (app.tenfoot(), app.display_style()) {
        (false, DisplayStyle::Icons) => (34, 6),
        (true, DisplayStyle::Icons) => (50, 11),
        (false, DisplayStyle::Boxes) => (22, 17),
        (true, DisplayStyle::Boxes) => (32, 26),
    }
}

fn draw_library(f: &mut Frame, app: &mut App, body: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    let vis = app.visible();
    let jobs: Vec<Job> = app
        .jobs
        .iter()
        .filter_map(|j| j.lock().ok().map(|g| g.clone()))
        .collect();
    let mut area = body;

    if app.sidebar_shown() && area.width >= 60 {
        let sw = (area.width / 5).clamp(26, 36);
        let [side, div, rest] = Layout::horizontal([
            Constraint::Length(sw),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(area);
        draw_sidebar(f, app, side);
        let line: Vec<Line> = (0..div.height)
            .map(|_| Line::from(Span::styled("│", Style::new().fg(t.mid))))
            .collect();
        rw(f, Paragraph::new(line), div);
        area = rest;
    } else if app.sidebar_shown() {
        app.side_focus = false;
    }

    let shelves = app.shelves();
    if ten && shelves.len() > 1 {
        let [tab_area, rest] =
            Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).areas(area);
        draw_shelf_tabs(f, app, tab_area, &shelves);
        area = rest;
    } else if !ten {
        let [head, rest] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
        let label = app.shelf.label().to_uppercase();
        let right = if app.filter.is_empty() {
            format!("{}", vis.len())
        } else {
            format!("{} match \"{}\"", vis.len(), app.filter)
        };
        section(
            f,
            head,
            &label,
            &right,
            Style::new().bg(t.dark).fg(t.white),
            &t,
        );
        area = rest;
    }

    let prog_h = progress_height(app, &jobs);
    let [grid_area, prog_area] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(prog_h)]).areas(area);
    draw_grid(
        f,
        app,
        grid_area.inner(Margin {
            horizontal: 1,
            vertical: 0,
        }),
        &vis,
    );
    if prog_h > 0 {
        draw_progress(f, app, prog_area, &jobs);
    }
}

/// The desktop side menu: games listed under collapsible category sections.
fn draw_sidebar(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    fill(f, area, Style::new().bg(t.bg));
    let rows = app.side_rows();
    let h = area.height as usize;
    if rows.is_empty() || h == 0 {
        return;
    }
    app.side_sel = app.side_sel.min(rows.len() - 1);
    // keep the highlighted row (or, without focus, the grid's game) on screen
    let anchor = if app.side_focus {
        Some(app.side_sel)
    } else {
        let id = app.selected_game().map(|g| g.id.clone());
        rows.iter().position(|r| match (r, &id) {
            (SideRow::Game { shelf, index }, Some(id)) => {
                *shelf == app.shelf && app.library.games[*index].id == *id
            }
            _ => false,
        })
    };
    if let Some(a) = anchor {
        if a < app.side_scroll {
            app.side_scroll = a;
        } else if a >= app.side_scroll + h {
            app.side_scroll = a + 1 - h;
        }
    }
    app.side_scroll = app.side_scroll.min(rows.len().saturating_sub(h));
    let sel_id = app.selected_game().map(|g| g.id.clone());
    let active = app.screen == Screen::Library && app.modal.is_none() && app.top_focus.is_none();
    let w = area.width as usize;
    for (k, row) in rows.iter().enumerate().skip(app.side_scroll).take(h) {
        let r = Rect::new(area.x, area.y + (k - app.side_scroll) as u16, area.width, 1);
        let focused = active && app.side_focus && k == app.side_sel;
        match row {
            SideRow::Header {
                shelf,
                count,
                collapsible,
            } => {
                let current = *shelf == app.shelf;
                let marker = match (collapsible, app.shelf_collapsed(shelf)) {
                    (false, _) => "",
                    (true, true) => "▸ ",
                    (true, false) => "▾ ",
                };
                let style = if focused {
                    Style::new().bg(t.accent).fg(t.accent_fg)
                } else if current {
                    Style::new().bg(t.dark).fg(t.bright)
                } else {
                    Style::new().bg(t.dark).fg(t.white)
                };
                section(
                    f,
                    r,
                    &format!("{}{}", marker, shelf.label().to_uppercase()),
                    &count.to_string(),
                    style,
                    &t,
                );
            }
            SideRow::Game { shelf, index } => {
                let g = &app.library.games[*index];
                let picked = *shelf == app.shelf && sel_id.as_deref() == Some(g.id.as_str());
                let running = app.running.contains_key(&g.id);
                let bg = if focused { t.dark } else { t.bg };
                let name_style = if focused {
                    Style::new().fg(t.bright).add_modifier(BOLD)
                } else if picked {
                    Style::new().fg(t.bright)
                } else {
                    Style::new().fg(t.fg)
                };
                let line = Line::from(vec![
                    Span::styled(
                        if running { " ● " } else { "   " },
                        Style::new().fg(t.bright),
                    ),
                    Span::styled(truncate(&g.name, w.saturating_sub(4)), name_style),
                ]);
                rw(f, Paragraph::new(line).style(Style::new().bg(bg)), r);
            }
        }
        app.hits.push((r, Hit::SideRow(k)));
    }
}

/// 10-foot UI: "All games" plus one tab per category; LB/RB switch.
fn draw_shelf_tabs(f: &mut Frame, app: &mut App, area: Rect, shelves: &[Shelf]) {
    let t = app.theme;
    fill(f, area, Style::new().bg(t.bg));
    let mut x = area.x + 1;
    let hint = Span::styled(" (LB) ◀ ", Style::new().fg(t.dim));
    let hw = hint.width() as u16;
    rw(f, Paragraph::new(hint), Rect::new(x, area.y + 1, hw, 1));
    x += hw;
    // scroll the tab row so the active tab is visible
    let labels: Vec<String> = shelves
        .iter()
        .map(|s| format!("{}  {}", s.label().to_uppercase(), app.shelf_games(s).len()))
        .collect();
    let active = shelves.iter().position(|s| *s == app.shelf).unwrap_or(0);
    let widths: Vec<u16> = labels
        .iter()
        .map(|l| l.chars().count() as u16 + 6)
        .collect();
    let room = area.right().saturating_sub(x + 9);
    let mut first = 0;
    while first < active && widths[first..=active].iter().map(|w| w + 1).sum::<u16>() > room {
        first += 1;
    }
    for (i, l) in labels.iter().enumerate().skip(first) {
        let w = widths[i];
        if x + w > area.right().saturating_sub(9) {
            break;
        }
        let r = Rect::new(x, area.y, w, area.height);
        let st = if i == active {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else {
            Style::new().bg(t.dark).fg(t.white)
        };
        button_block(f, r, l, st, i == active, &t);
        app.hits.push((r, Hit::ShelfTab(i)));
        x += w + 1;
    }
    let hint = Span::styled(" ▶ (RB) ", Style::new().fg(t.dim));
    let hw = hint.width() as u16;
    rw(
        f,
        Paragraph::new(hint),
        Rect::new(area.right().saturating_sub(hw + 1), area.y + 1, hw, 1),
    );
}

fn progress_height(app: &App, jobs: &[Job]) -> u16 {
    let n = jobs.len() + app.installing.is_some() as usize + app.busy.len();
    if n == 0 {
        0
    } else {
        n as u16 * if app.tenfoot() { 3 } else { 1 } + 1
    }
}

/// Download / installer progress bars (shown at the bottom of the grid panel).
fn draw_progress(f: &mut Frame, app: &mut App, area: Rect, jobs: &[Job]) {
    let t = app.theme;
    let ten = app.tenfoot();
    let per = if ten { 3 } else { 1 };
    rw(
        f,
        Paragraph::new(Span::styled(
            format!("{} Downloads & installs ", "─".repeat(2)),
            Style::new().fg(t.dim),
        )),
        Rect::new(area.x, area.y, area.width, 1),
    );
    let mut y = area.y + 1;
    let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    let si = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() / 100)
        .unwrap_or(0) as usize)
        % spin.len();
    let mut busy: Vec<(String, String, std::time::Instant)> = app
        .busy
        .iter()
        .map(|(id, (l, at))| (id.clone(), l.clone(), *at))
        .collect();
    busy.sort_by_key(|b| b.2);
    for (id, label, at) in busy {
        let name = app
            .library
            .get(&id)
            .map(|g| g.name.clone())
            .or_else(|| app.installing.clone())
            .unwrap_or_default();
        let e = at.elapsed().as_secs();
        let limit = crate::app::prefix_init_timeout().as_secs();
        let text = format!(
            " {} {} for {} — {}:{:02} (gives up after {}:{:02}) · Ctrl+K stops",
            spin[si],
            label,
            name,
            e / 60,
            e % 60,
            limit / 60,
            limit % 60
        );
        let r = Rect::new(area.x, y, area.width, per);
        let p = Paragraph::new(Span::styled(
            text,
            Style::new().fg(t.accent).add_modifier(BOLD),
        ));
        if ten {
            rw(
                f,
                p.block(Block::bordered().border_style(Style::new().fg(t.border))),
                r,
            );
        } else {
            rw(f, p, r);
        }
        y += per;
    }
    if let Some(name) = &app.installing {
        let text = format!(
            " {} Installer running for {} — finish the setup window, then pick the game's .exe · Ctrl+K stops it",
            spin[si], name
        );
        let r = Rect::new(area.x, y, area.width, per);
        let p = Paragraph::new(Span::styled(
            text,
            Style::new().fg(t.accent).add_modifier(BOLD),
        ));
        if ten {
            rw(
                f,
                p.block(Block::bordered().border_style(Style::new().fg(t.border))),
                r,
            );
        } else {
            rw(f, p, r);
        }
        y += per;
    }
    for j in jobs {
        if y + per > area.bottom() {
            break;
        }
        let pct = j.ratio() * 100.0;
        let (label, color) = match &j.stage {
            Stage::Downloading => (
                format!(
                    "Downloading {}  {:.0}%  ({} / {})",
                    j.label,
                    pct,
                    downloads::human_size(j.done),
                    downloads::human_size(j.total)
                ),
                t.accent,
            ),
            Stage::Extracting => (format!("Extracting {}  {:.0}%", j.label, pct), t.accent),
            Stage::Done => (format!("✓ {} installed", j.label), t.ok),
            Stage::Failed(e) => (format!("✗ {} failed: {}", j.label, e), t.danger),
        };
        let mut g = Gauge::default()
            .ratio(j.ratio())
            .label(Span::styled(
                label,
                Style::new().fg(t.fg).add_modifier(BOLD),
            ))
            .gauge_style(Style::new().fg(color).bg(t.surface))
            .use_unicode(true);
        if ten {
            g = g.block(Block::bordered().border_style(Style::new().fg(t.border)));
        }
        rw(f, g, Rect::new(area.x, y, area.width, per));
        y += per;
    }
}

fn draw_grid(f: &mut Frame, app: &mut App, area: Rect, vis: &[usize]) {
    let t = app.theme;
    if area.width < 4 || area.height < 2 {
        return;
    }
    if vis.is_empty() {
        let msg = if app.library.games.is_empty() {
            vec![
                Line::from(Span::styled(
                    "Your library is empty",
                    Style::new().fg(t.fg).add_modifier(BOLD),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "Press A (or click + Add Game) to add a Windows game, app or installer.",
                    Style::new().fg(t.dim),
                )),
                Line::from(Span::styled(
                    if app.runners.is_empty() {
                        "No Wine/Proton found yet — install wine, or enable Proton downloads in ⚙ Options."
                    } else {
                        ""
                    },
                    Style::new().fg(t.danger),
                )),
            ]
        } else {
            vec![Line::from(Span::styled(
                "No games match your search (Esc clears it)",
                Style::new().fg(t.dim),
            ))]
        };
        let r = centered(area, area.width, 5);
        rw(
            f,
            Paragraph::new(msg)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            r,
        );
        return;
    }
    let (tw, th) = tile_size(app);
    let cols = (area.width / tw).max(1) as usize;
    let tile_w = area.width / cols as u16;
    let th = th.min(area.height);
    let rows_vis = (area.height / th).max(1) as usize;
    app.grid_cols = cols;
    app.grid_rows_vis = rows_vis;
    let sel = app.sel.min(vis.len() - 1);
    let sel_row = sel / cols;
    if sel_row < app.grid_scroll {
        app.grid_scroll = sel_row;
    } else if sel_row >= app.grid_scroll + rows_vis {
        app.grid_scroll = sel_row + 1 - rows_vis;
    }
    let total_rows = vis.len().div_ceil(cols);
    app.grid_scroll = app.grid_scroll.min(total_rows.saturating_sub(rows_vis));

    for r in 0..rows_vis {
        for c in 0..cols {
            let idx = (app.grid_scroll + r) * cols + c;
            if idx >= vis.len() {
                break;
            }
            let rect = Rect::new(
                area.x + c as u16 * tile_w,
                area.y + r as u16 * th,
                tile_w,
                th,
            );
            let selected = idx == sel && app.top_focus.is_none() && app.screen == Screen::Library;
            draw_tile(f, app, rect, vis[idx], selected);
            app.hits.push((rect, Hit::Tile(idx)));
        }
    }
    if total_rows > rows_vis {
        let more_up = app.grid_scroll > 0;
        let more_down = app.grid_scroll + rows_vis < total_rows;
        let s = format!(
            "{}{} row {}/{}",
            if more_up { "▲" } else { " " },
            if more_down { "▼" } else { " " },
            sel_row + 1,
            total_rows
        );
        let w = s.chars().count() as u16;
        rw(
            f,
            Paragraph::new(Span::styled(s, Style::new().fg(t.dim))),
            Rect::new(
                area.right().saturating_sub(w),
                area.bottom().saturating_sub(1),
                w,
                1,
            ),
        );
    }
}

fn draw_tile(f: &mut Frame, app: &mut App, rect: Rect, gi: usize, selected: bool) {
    let g = app.library.games[gi].clone();
    let t = app.theme;
    let ten = app.tenfoot();
    let running = app.running.contains_key(&g.id);
    let r = Rect {
        width: rect.width.saturating_sub(1),
        ..rect
    };
    let (bt, bs) = if selected {
        (
            BorderType::Thick,
            Style::new().fg(t.accent).add_modifier(BOLD),
        )
    } else {
        (BorderType::Plain, Style::new().fg(t.border))
    };
    let bg = if selected { t.select_bg } else { t.bg };
    let block = Block::bordered()
        .border_type(bt)
        .border_style(bs)
        .style(Style::new().bg(bg).fg(t.fg));
    let inner = block.inner(r);
    rw(f, block, r);
    if inner.width < 4 || inner.height < 1 {
        return;
    }
    let name = if ten {
        g.name.to_uppercase()
    } else {
        g.name.clone()
    };
    let name_style = Style::new().fg(t.fg).add_modifier(BOLD);

    match app.display_style() {
        DisplayStyle::Icons => {
            let ih = inner.height;
            let iw = (ih * 2).min(inner.width / 3);
            let icon_rect = Rect::new(inner.x + 1, inner.y, iw, ih);
            let pic = g.icon.clone().or(g.cover.clone());
            draw_picture(f, app, icon_rect, pic, &g.name, false);
            let tx = icon_rect.right() + 2;
            if tx >= inner.right() {
                return;
            }
            let text_rect = Rect::new(tx, inner.y, inner.right() - tx, inner.height);
            let mut lines = Vec::new();
            if ten && inner.height > 6 {
                lines.push(Line::from(""));
            }
            lines.push(Line::from(Span::styled(name, name_style)));
            if ten {
                lines.push(Line::from(""));
            }
            lines.push(Line::from(Span::styled(
                match g.runner_kind {
                    crate::runners::RunnerKind::Native => {
                        format!("Linux · {}", crate::native::describe(&g.exe, &g.args))
                    }
                    k => format!("{} · {}", k.label(), app.runner_name(&g.runner)),
                },
                Style::new().fg(t.dim),
            )));
            lines.push(if running {
                Line::from(Span::styled(
                    "● Running",
                    Style::new().fg(t.ok).add_modifier(BOLD),
                ))
            } else {
                Line::from(Span::styled(
                    match g.last_played {
                        Some(ts) => format!("Played {}", library::format_date(ts)),
                        None => "Never played".into(),
                    },
                    Style::new().fg(t.dim),
                ))
            });
            rw(
                f,
                Paragraph::new(lines).wrap(Wrap { trim: true }),
                text_rect,
            );
        }
        DisplayStyle::Boxes => {
            let name_h: u16 = 2;
            if inner.height <= name_h + 1 {
                rw(f, Paragraph::new(Span::styled(name, name_style)), inner);
                return;
            }
            let cover_rect = Rect::new(inner.x, inner.y, inner.width, inner.height - name_h);
            let pic = g.cover.clone().or(g.icon.clone());
            draw_picture(f, app, cover_rect, pic, &g.name, true);
            let mut label = vec![Span::styled(
                truncate(&name, inner.width as usize * 2),
                name_style,
            )];
            if running {
                label.insert(0, Span::styled("● ", Style::new().fg(t.ok)));
            }
            rw(
                f,
                Paragraph::new(Line::from(label))
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true }),
                Rect::new(inner.x, cover_rect.bottom(), inner.width, name_h),
            );
        }
    }
}

// ------------------------------------------------------------------ details page

fn draw_details(f: &mut Frame, app: &mut App, body: Rect) {
    let Some(g) = app.detail_game().cloned() else {
        return;
    };
    let t = app.theme;
    let ten = app.tenfoot();
    let block = panel(&t, " Game ".into());
    let inner = block.inner(body).inner(Margin {
        horizontal: 2,
        vertical: 1,
    });
    rw(f, block, body);

    let art_w = (if ten { 46 } else { 30 }).min(inner.width / 2);
    let [art, _, info] = Layout::horizontal([
        Constraint::Length(art_w),
        Constraint::Length(3),
        Constraint::Min(10),
    ])
    .areas(inner);
    let cover_h = ((art.width as f32) * 0.75).round() as u16;
    let cover_rect = Rect::new(art.x, art.y, art.width, cover_h.min(art.height));
    let pic = g.cover.clone().or(g.icon.clone());
    draw_picture(f, app, cover_rect, pic, &g.name, true);

    let btns = app.detail_buttons();
    let play_h: u16 = if ten { 5 } else { 3 };
    let small_h: u16 = 3;
    let gap: u16 = if ten { 1 } else { 0 };
    // Play on its own row; the other buttons in two columns when there's room.
    let bw = (if ten { 42 } else { 28 }).min(info.width);
    let cols: usize = if info.width >= bw * 2 + 2 { 2 } else { 1 };
    app.detail_cols = cols;
    let small_rows = (btns.len() - 1).div_ceil(cols) as u16;
    let buttons_h = play_h + small_rows * (small_h + gap) + gap + 1;
    let [text_area, btn_area] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(buttons_h)]).areas(info);

    let label = |s: &str| Span::styled(format!("{:<13}", s), Style::new().fg(t.dim));
    let value = |s: String| Span::styled(s, Style::new().fg(t.fg));
    let title = if ten {
        g.name.to_uppercase()
    } else {
        g.name.clone()
    };
    let mut lines = vec![
        Line::from(Span::styled(
            title,
            Style::new().fg(t.accent).add_modifier(BOLD),
        )),
        Line::from(""),
        Line::from(vec![label("Runner"), value(app.runner_text(&g))]),
        Line::from(vec![
            label("Playtime"),
            value(library::format_duration(g.playtime_secs)),
        ]),
        Line::from(vec![
            label("Last played"),
            value(
                g.last_played
                    .map(library::format_date)
                    .unwrap_or_else(|| "never".into()),
            ),
        ]),
        Line::from(vec![
            label("Categories"),
            value(if g.categories.is_empty() {
                "none (E to add)".into()
            } else {
                g.categories.join(", ")
            }),
        ]),
    ];
    if !ten {
        let pw = (text_area.width as usize).saturating_sub(14);
        let native = g.runner_kind == crate::runners::RunnerKind::Native;
        let command = if native && !g.args.is_empty() {
            format!("{} {}", g.exe.display(), g.args)
        } else {
            g.exe.display().to_string()
        };
        lines.push(Line::from(vec![
            label(if native { "Command" } else { "Executable" }),
            value(truncate_left(&command, pw)),
        ]));
        if let Some(r) = g.rom.as_ref().filter(|_| native) {
            lines.push(Line::from(vec![
                label("Game file"),
                value(truncate_left(&r.display().to_string(), pw)),
            ]));
        }
        if !native {
            lines.push(Line::from(vec![
                label("Prefix"),
                value(truncate_left(&g.prefix.display().to_string(), pw)),
            ]));
        }
    }
    lines.push(Line::from(""));
    if g.description.trim().is_empty() {
        lines.push(Line::from(Span::styled(
            "No description yet — press E to add one.",
            Style::new().fg(t.dim).add_modifier(Modifier::ITALIC),
        )));
    } else {
        for l in g.description.lines() {
            lines.push(Line::from(Span::styled(
                l.to_string(),
                Style::new().fg(t.fg),
            )));
        }
    }
    rw(
        f,
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        text_area,
    );

    let running = app.running.contains_key(&g.id);
    let tool = app.tool_runs.get(&g.id).cloned();
    let word = gamecfg::runner_word(g.runner_kind);
    for (i, h) in btns.iter().enumerate() {
        let (x, y, w, hgt) = if i == 0 {
            (btn_area.x, btn_area.y + 1, bw, play_h)
        } else {
            let p = i - 1;
            let (row, col) = ((p / cols) as u16, (p % cols) as u16);
            (
                btn_area.x + col * (bw + 2),
                btn_area.y + 1 + play_h + gap + row * (small_h + gap),
                bw,
                small_h,
            )
        };
        if y + hgt > btn_area.bottom() {
            continue;
        }
        let rect = Rect::new(x, y, w, hgt);
        let focused = app.detail_sel == i && app.modal.is_none();
        let owned: String;
        let (text, style) = match h {
            Hit::Play => (
                match (&tool, running) {
                    (Some(l), _) => {
                        owned = truncate(&format!("■  STOP {}", l), w as usize - 4);
                        owned.as_str()
                    }
                    (None, true) => "■  STOP",
                    (None, false) => "▶  PLAY",
                },
                Style::new()
                    .bg(if running { t.ok } else { t.accent })
                    .fg(t.accent_fg)
                    .add_modifier(BOLD),
            ),
            Hit::LaunchOpt(k) => {
                owned = truncate(
                    &format!(
                        "▶  {}",
                        g.launch_options
                            .get(*k)
                            .map(|o| o.name.as_str())
                            .unwrap_or("")
                    ),
                    w as usize - 4,
                );
                (
                    owned.as_str(),
                    Style::new().bg(t.bg).fg(t.accent).add_modifier(BOLD),
                )
            }
            Hit::GameOpts => {
                owned = format!("⚙  {} options", word);
                (
                    owned.as_str(),
                    Style::new().bg(t.bg).fg(t.fg).add_modifier(BOLD),
                )
            }
            Hit::Mods => ("✚  Mods", Style::new().bg(t.bg).fg(t.fg).add_modifier(BOLD)),
            Hit::Saves => (
                "▣  Saves",
                Style::new().bg(t.bg).fg(t.fg).add_modifier(BOLD),
            ),
            Hit::Uninstall => (
                "✖  Uninstall",
                Style::new().bg(t.bg).fg(t.danger).add_modifier(BOLD),
            ),
            Hit::Cover => (
                "✎  Customize Cover",
                Style::new().bg(t.bg).fg(t.fg).add_modifier(BOLD),
            ),
            Hit::Profile => (
                "◈  Controller profile",
                Style::new().bg(t.bg).fg(t.fg).add_modifier(BOLD),
            ),
            Hit::ViewLog => (
                "▤  View last log",
                Style::new().bg(t.bg).fg(t.dim).add_modifier(BOLD),
            ),
            _ => ("", Style::new()),
        };
        button_block(f, rect, text, style, focused, &t);
        app.hits.push((rect, *h));
    }
}

// ------------------------------------------------------------------ proton options / mods

fn draw_game_page(f: &mut Frame, app: &mut App, body: Rect) {
    let all_saves = app.screen == Screen::Saves;
    let game_saves = app.screen == Screen::GameSaves;
    let g = match app.detail_game().cloned() {
        Some(g) if !all_saves => g,
        _ if all_saves => library::Game::default(),
        _ => return,
    };
    let t = app.theme;
    let ten = app.tenfoot();
    let mods = app.screen == Screen::Mods;
    let w = body.width.min(if ten { 130 } else { 110 });
    let rect = Rect::new(body.x + (body.width - w) / 2, body.y, w, body.height);
    let title = if mods {
        " Mods ".to_string()
    } else if all_saves || game_saves {
        " Saves ".to_string()
    } else {
        format!(" {} options ", gamecfg::runner_word(g.runner_kind))
    };
    let block = panel(&t, title);
    let inner = block.inner(rect).inner(Margin {
        horizontal: 2,
        vertical: 1,
    });
    rw(f, block, rect);

    // What these settings apply to.
    let pw = (inner.width as usize).saturating_sub(14);
    let label = |s: &str| Span::styled(format!("{:<13}", s), Style::new().fg(t.dim));
    let mut head = vec![Line::from(Span::styled(
        if all_saves {
            "All games".to_string()
        } else {
            g.name.clone()
        },
        Style::new().fg(t.accent).add_modifier(BOLD),
    ))];
    if all_saves {
        let with = app
            .save_info
            .values()
            .filter(|i| !i.locs.is_empty())
            .count();
        let backups: usize = app.save_info.values().map(|i| i.backups.len()).sum();
        head.push(Line::from(Span::styled(
            format!(
                "{} game{} with saves · {} backup{}",
                with,
                if with == 1 { "" } else { "s" },
                backups,
                if backups == 1 { "" } else { "s" }
            ),
            Style::new().fg(t.dim),
        )));
    } else if game_saves {
        let dir = app.game_backups_dir(&g.id).unwrap_or_default();
        head.push(Line::from(vec![
            label("Backups in"),
            Span::raw(truncate_left(&dir.display().to_string(), pw)),
        ]));
        head.push(Line::from(vec![
            label("Saves"),
            Span::raw(crate::savescfg::summary(app.save_info.get(&g.id), true)),
        ]));
        if let Some(s) = crate::saves::shared_set(&g) {
            let n = app.sharing(&g).len();
            head.push(Line::from(vec![
                label("Shared"),
                Span::styled(
                    if n > 1 {
                        format!(
                            "{}'s memory cards and save states: these backups are the same for all {} of its entries",
                            s.name, n
                        )
                    } else {
                        format!(
                            "{}'s memory cards and save states: every game added for it shares these backups",
                            s.name
                        )
                    },
                    Style::new().fg(t.dim),
                ),
            ]));
        }
    } else if mods {
        head.push(Line::from(vec![
            label("Game folder"),
            Span::raw(truncate_left(
                &gamecfg::game_dir(&g)
                    .map(|d| d.display().to_string())
                    .unwrap_or_else(|| "not found".into()),
                pw,
            )),
        ]));
    } else {
        head.push(Line::from(vec![
            label("Runner"),
            Span::raw(app.runner_text(&g)),
        ]));
        if g.runner_kind != crate::runners::RunnerKind::Native {
            head.push(Line::from(vec![
                label("Prefix"),
                Span::raw(truncate_left(&g.prefix.display().to_string(), pw)),
            ]));
        }
    }
    if let Some(l) = app.save_job.as_ref().filter(|_| all_saves || game_saves) {
        head.push(Line::from(Span::styled(
            format!("● working: {}…", l),
            Style::new().fg(t.ok),
        )));
    } else if all_saves {
    } else if let Some((_, l)) = app.mod_job.as_ref().filter(|(id, _)| *id == g.id) {
        head.push(Line::from(Span::styled(
            format!("● working: {}…", l),
            Style::new().fg(t.ok),
        )));
    } else if let Some(l) = app.tool_runs.get(&g.id) {
        head.push(Line::from(Span::styled(
            format!(
                "● running: {}  (Ctrl+K or Stop on the game page stops it)",
                l
            ),
            Style::new().fg(t.ok),
        )));
    } else if app.running.contains_key(&g.id) {
        head.push(Line::from(Span::styled(
            "● the game is running — changes apply the next time it starts",
            Style::new().fg(t.ok),
        )));
    }
    let head_h = head.len() as u16 + 1;
    let [head_area, list_area, help_area] = Layout::vertical([
        Constraint::Length(head_h),
        Constraint::Min(3),
        Constraint::Length(3),
    ])
    .areas(inner);
    rw(f, Paragraph::new(head), head_area);

    let rows = app.page_rows();
    let rh: u16 = if ten { 2 } else { 1 };
    let vis = (list_area.height / rh).max(1) as usize;
    let sel = app.page_sel.min(rows.len().saturating_sub(1));
    let mut start = if sel >= vis { sel + 1 - vis } else { 0 };
    // Keep a section's header in view with its first row.
    if start > 0 && start == sel && matches!(rows.get(sel - 1), Some(PageRow::Section(_))) {
        start -= 1;
    }
    let dim = Style::new().fg(t.dim);
    let add = Style::new().fg(t.accent).add_modifier(BOLD);
    for (k, row) in rows.iter().enumerate().skip(start).take(vis) {
        let r = Rect::new(
            list_area.x,
            list_area.y + (k - start) as u16 * rh,
            list_area.width,
            rh,
        );
        if let PageRow::Section(name) = row {
            let sr = Rect::new(r.x, r.y + rh - 1, r.width, 1);
            section(
                f,
                sr,
                &name.to_uppercase(),
                "",
                Style::new().bg(t.dark).fg(t.white),
                &t,
            );
            continue;
        }
        let spans: Vec<Span<'static>> = match row {
            PageRow::Section(_) => vec![],
            PageRow::Info(s) => vec![Span::styled(s.clone(), dim.add_modifier(Modifier::ITALIC))],
            PageRow::Tool(tool) => {
                let on = g.tools.on(*tool);
                let installed = crate::runners::which(tool.program()).is_some();
                vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { t.accent } else { t.dim }),
                    ),
                    Span::raw(tool.name()),
                    Span::styled(format!("  {}", tool.about()), dim),
                    Span::styled(
                        if installed { "" } else { "  (not installed)" },
                        Style::new().fg(t.danger),
                    ),
                ]
            }
            PageRow::Hide => {
                if g.hidden {
                    vec![
                        Span::raw("Show in library"),
                        Span::styled("  it's hidden: listed under Hidden only", dim),
                    ]
                } else {
                    vec![
                        Span::raw("Hide from library"),
                        Span::styled("  keep it, but out of the lists (Hidden shows it)", dim),
                    ]
                }
            }
            PageRow::DesktopShortcut => {
                if crate::shortcuts::desktop_file(&g).exists() {
                    vec![
                        Span::raw("Remove from applications menu"),
                        Span::styled("  it's there now", dim),
                    ]
                } else {
                    vec![
                        Span::raw("Add to applications menu"),
                        Span::styled("  start it from your desktop's menu or launcher", dim),
                    ]
                }
            }
            PageRow::SteamShortcut => vec![
                Span::raw("Add to Steam"),
                Span::styled(
                    "  as a non-Steam game, with its cover (close Steam first)",
                    dim,
                ),
            ],
            PageRow::GamescopeArgs => vec![
                Span::styled("    Gamescope options  ", dim),
                Span::styled(g.tools.gamescope_args(), Style::new().fg(t.white)),
                Span::styled("  (Enter to change)", dim),
            ],
            PageRow::Winecfg => vec![
                Span::raw("Run winecfg"),
                Span::styled(
                    "  Wine's settings: Windows version, libraries, drives, audio",
                    dim,
                ),
            ],
            PageRow::Runtimes => vec![
                Span::raw("Install runtimes…"),
                Span::styled("  Visual C++, DirectX, .NET… with winetricks", dim),
            ],
            PageRow::OpenPrefix => vec![
                Span::raw("Open prefix folder"),
                Span::styled("  the prefix's drive C: in your file manager", dim),
            ],
            PageRow::Env(i) => match g.env.get(*i) {
                Some(e) => vec![
                    Span::styled(e.key.clone(), Style::new().fg(t.white)),
                    Span::styled("=", dim),
                    Span::raw(e.value.clone()),
                ],
                None => vec![],
            },
            PageRow::AddEnv => vec![
                Span::styled("+ Add variable…", add),
                Span::styled("  e.g. DXVK_ASYNC=1, PROTON_ENABLE_WAYLAND=1", dim),
            ],
            PageRow::Dll(i) => match g.dll_overrides.get(*i) {
                Some(o) => vec![
                    Span::styled(format!("{}.dll", o.name), Style::new().fg(t.white)),
                    Span::styled("  → ", dim),
                    Span::raw(o.mode.label()),
                    Span::styled("  (←→ change)", dim),
                ],
                None => vec![],
            },
            PageRow::AddDll => vec![
                Span::styled("+ Add override…", add),
                Span::styled("  load a DLL from the game's folder instead of Wine's", dim),
            ],
            PageRow::OpenGame => vec![
                Span::raw("Open game folder"),
                Span::styled("  where most mods are copied to", dim),
            ],
            PageRow::RunExe => vec![
                Span::raw("Run a program in this prefix…"),
                Span::styled("  a mod manager, patcher or mod installer", dim),
            ],
            PageRow::Launch(i) => match g.launch_options.get(*i) {
                Some(o) => {
                    let file = o
                        .exe
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    vec![
                        Span::styled("▶ ", Style::new().fg(t.accent)),
                        Span::styled(o.name.clone(), Style::new().fg(t.white)),
                        Span::styled(
                            format!(
                                "  {}{}",
                                file,
                                if o.args.is_empty() {
                                    String::new()
                                } else {
                                    format!(" {}", o.args)
                                }
                            ),
                            dim,
                        ),
                    ]
                }
                None => vec![],
            },
            PageRow::AddLaunch => vec![
                Span::styled("+ Add launch option…", add),
                Span::styled(
                    "  e.g. a script extender's loader; shown as a Play button",
                    dim,
                ),
            ],
            PageRow::ModRoot => {
                let root = app.mod_root(&g);
                vec![
                    Span::styled(format!("{:<13}", "Install into"), dim),
                    Span::raw(truncate_left(
                        &root
                            .map(|d| d.display().to_string())
                            .unwrap_or_else(|| "not found — choose a folder".into()),
                        (r.width as usize).saturating_sub(18),
                    )),
                ]
            }
            PageRow::Mod(i) => match app.page_mods.mods.get(*i) {
                Some(m) => {
                    let over = app.page_mods.overridden(*i);
                    let mut v = vec![
                        Span::styled(
                            if m.enabled { "[x] " } else { "[ ] " },
                            Style::new().fg(if m.enabled { t.accent } else { t.dim }),
                        ),
                        Span::styled(
                            m.name.clone(),
                            Style::new().fg(if m.enabled { t.white } else { t.dim }),
                        ),
                        Span::styled(
                            format!(
                                "  {} file{} · {}",
                                m.files.len(),
                                if m.files.len() == 1 { "" } else { "s" },
                                m.source
                            ),
                            dim,
                        ),
                    ];
                    if m.enabled && over > 0 {
                        v.push(Span::styled(
                            format!("  · {} replaced by mods below", over),
                            Style::new().fg(t.bright),
                        ));
                    }
                    v
                }
                None => vec![],
            },
            PageRow::AddModArchive => vec![
                Span::styled("+ Install mod from archive…", add),
                Span::styled(
                    "  .zip, .7z, .tar.gz — e.g. a download from a mod site",
                    dim,
                ),
            ],
            PageRow::AddModFolder => vec![
                Span::styled("+ Install mod from a folder…", add),
                Span::styled("  an unpacked mod (use this for .rar files)", dim),
            ],
            PageRow::SaveLoc(i) => match app.save_info.get(&g.id).and_then(|s| s.locs.get(*i)) {
                Some((l, st)) => {
                    let how = match l.how {
                        library::SaveHow::Preset => "emulator",
                        library::SaveHow::Found => "found",
                        library::SaveHow::Added => "added",
                    };
                    let info = if st.files == 0 {
                        "  empty".to_string()
                    } else {
                        format!(
                            "  {} file{} · {}{}",
                            st.files,
                            if st.files == 1 { "" } else { "s" },
                            crate::downloads::human_size(st.bytes),
                            st.newest
                                .map(|n| format!(" · {}", library::format_local(n)))
                                .unwrap_or_default()
                        )
                    };
                    let used = l.label.chars().count() + info.chars().count() + how.len() + 8;
                    vec![
                        Span::styled(l.label.clone(), Style::new().fg(t.white)),
                        Span::styled(info, dim),
                        Span::styled(format!("  [{}]  ", how), Style::new().fg(t.accent)),
                        Span::styled(
                            truncate_left(
                                &l.path.display().to_string(),
                                (r.width as usize).saturating_sub(used),
                            ),
                            dim,
                        ),
                    ]
                }
                None => vec![],
            },
            PageRow::AddSaveLoc => vec![
                Span::styled("+ Add save folder…", add),
                Span::styled("  a folder the game or emulator keeps saves in", dim),
            ],
            PageRow::BackupNow => vec![
                Span::raw("Back up now"),
                Span::styled("  copy every save location into a new backup", dim),
            ],
            PageRow::AutoBackup => {
                let on = !g.no_auto_backup;
                vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { t.accent } else { t.dim }),
                    ),
                    Span::raw("Back up after playing"),
                    Span::styled(
                        format!("  keeps the newest {}", app.settings.saves_keep),
                        dim,
                    ),
                ]
            }
            PageRow::Backup(i) => match app.save_info.get(&g.id).and_then(|s| s.backups.get(*i)) {
                Some(b) => vec![
                    Span::styled("↺ ", Style::new().fg(t.accent)),
                    Span::styled(library::format_local(b.time), Style::new().fg(t.white)),
                    Span::styled(
                        format!(
                            "  {} · {}",
                            b.kind_label(),
                            crate::downloads::human_size(b.bytes)
                        ),
                        dim,
                    ),
                ],
                None => vec![],
            },
            PageRow::OpenBackups => vec![
                Span::raw("Open backups folder"),
                Span::styled("  the .zip backups in your file manager", dim),
            ],
            PageRow::SavesDir => vec![
                Span::styled(format!("{:<16}", "Backups folder"), dim),
                Span::raw(truncate_left(
                    &app.saves_base().display().to_string(),
                    (r.width as usize).saturating_sub(22),
                )),
            ],
            PageRow::SavesKeep => vec![
                Span::styled(format!("{:<16}", "Keep"), dim),
                Span::raw(format!("◀ {} ▶", app.settings.saves_keep)),
                Span::styled(
                    "  automatic backups per game (by-hand ones are never removed)",
                    dim,
                ),
            ],
            PageRow::BackupAll => vec![
                Span::raw("Back up all games now"),
                Span::styled("  every game that has save locations", dim),
            ],
            PageRow::SaveGame(id) => match app.library.get(id) {
                Some(sg) => vec![
                    Span::styled(
                        format!("{:<34}", truncate(&app.saves_name(sg), 33)),
                        Style::new().fg(t.white),
                    ),
                    Span::styled(crate::savescfg::summary(app.save_info.get(id), false), dim),
                ],
                None => vec![],
            },
            PageRow::Loader(name) => {
                let on = g
                    .dll_override(name)
                    .map(|o| {
                        !matches!(
                            o.mode,
                            library::DllMode::Builtin | library::DllMode::Disabled
                        )
                    })
                    .unwrap_or(false);
                vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { t.accent } else { t.dim }),
                    ),
                    Span::styled(format!("{}.dll", name), Style::new().fg(t.white)),
                    Span::styled(
                        if on {
                            "  the game's copy is loaded (the mod runs)"
                        } else {
                            "  Wine loads its own copy — tick to load the mod"
                        },
                        dim,
                    ),
                ]
            }
        };
        let is_sel = k == sel && app.modal.is_none() && row.selectable();
        let style = if is_sel {
            Style::new().bg(t.select_bg).fg(t.fg).add_modifier(BOLD)
        } else {
            Style::new().fg(t.fg)
        };
        let mut line = vec![Span::styled(
            if is_sel { "▶ " } else { "  " },
            Style::new().fg(t.accent),
        )];
        line.extend(spans);
        rw(f, Paragraph::new(Line::from(line)).style(style), r);
        if row.selectable() {
            app.hits.push((r, Hit::PageRow(k)));
        }
    }

    let help = if all_saves {
        "Pick a game to see its save locations and backups. Backups are .zip files; restoring one first backs up what's there now, so nothing is lost."
    } else if game_saves {
        "Wine/Proton games' save folders are found after you play; emulators' are known. Enter on a backup restores it (E or Del to delete). Removing a location only stops backing it up."
    } else if mods {
        "Installed mods: Enter switches one on/off, E moves, renames or removes it; later mods win when files clash. Mods that replace a Windows DLL (dinput8, winhttp, version, dxgi…) only run when ticked under Mod loaders. Launch options become extra Play buttons."
    } else {
        "These apply to every launch of this game, its launch options and the programs run in its prefix. The game's log lists them."
    };
    rw(
        f,
        Paragraph::new(Span::styled(help, Style::new().fg(t.dim))).wrap(Wrap { trim: true }),
        help_area,
    );
}

// ------------------------------------------------------------------ themes

fn draw_themes(f: &mut Frame, app: &mut App, body: Rect) {
    use crate::themecfg::ThemeRow;
    let t = app.theme;
    let ten = app.tenfoot();
    let w = body.width.min(if ten { 140 } else { 124 });
    let rect = Rect::new(body.x + (body.width - w) / 2, body.y, w, body.height);
    let block = panel(&t, " Themes ".into());
    let inner = block.inner(rect).inner(Margin {
        horizontal: 2,
        vertical: 1,
    });
    rw(f, block, rect);
    let preview_w = if inner.width >= 96 { 42 } else { 0 };
    let [list_col, _, preview_col] = Layout::horizontal([
        Constraint::Min(40),
        Constraint::Length(if preview_w > 0 { 2 } else { 0 }),
        Constraint::Length(preview_w),
    ])
    .areas(inner);
    let [list_area, help_area] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(3)]).areas(list_col);

    let rows = app.theme_rows();
    let src = crate::theme::source(t.name);
    let rh: u16 = if ten { 2 } else { 1 };
    let vis = (list_area.height / rh).max(1) as usize;
    let sel = app.theme_sel.min(rows.len().saturating_sub(1));
    let mut start = if sel >= vis { sel + 1 - vis } else { 0 };
    if start > 0 && start == sel && matches!(rows.get(sel - 1), Some(ThemeRow::Section(_))) {
        start -= 1;
    }
    let dim = Style::new().fg(t.dim);
    let add = Style::new().fg(t.accent).add_modifier(BOLD);
    let all = crate::theme::all();
    for (k, row) in rows.iter().enumerate().skip(start).take(vis) {
        let r = Rect::new(
            list_area.x,
            list_area.y + (k - start) as u16 * rh,
            list_area.width,
            rh,
        );
        if let ThemeRow::Section(name) = row {
            let sr = Rect::new(r.x, r.y + rh - 1, r.width, 1);
            section(
                f,
                sr,
                &name.to_uppercase(),
                "",
                Style::new().bg(t.dark).fg(t.white),
                &t,
            );
            continue;
        }
        let spans: Vec<Span<'static>> = match row {
            ThemeRow::Section(_) => vec![],
            ThemeRow::Info(s) => vec![Span::styled(
                truncate(s, r.width as usize - 2),
                dim.add_modifier(Modifier::ITALIC),
            )],
            ThemeRow::Pick(name) => {
                let th = all.iter().find(|x| x.name == *name).copied().unwrap_or(t);
                let current = *name == t.name;
                let mut v = vec![
                    Span::styled(if current { "● " } else { "○ " }, Style::new().fg(t.accent)),
                    Span::styled("██", Style::new().fg(th.accent)),
                    Span::styled("██", Style::new().fg(th.dark)),
                    Span::styled("██ ", Style::new().fg(th.bg)),
                    Span::styled(format!("{:<14}", name), Style::new().fg(t.white)),
                ];
                v.push(Span::styled(
                    match *name {
                        "terminal" => "your terminal's own colours",
                        "contrast" => "high contrast",
                        "no-color" => "no colours (as NO_COLOR)",
                        n if crate::theme::is_builtin(n) => "built in",
                        _ => "custom",
                    },
                    dim,
                ));
                v
            }
            ThemeRow::New => vec![
                Span::styled("+ New theme", add),
                Span::styled(format!("  an editable copy of {}", t.name), dim),
            ],
            ThemeRow::OpenFolder => vec![
                Span::raw("Open themes folder"),
                Span::styled(
                    format!(
                        "  {}",
                        truncate_left(&app.themes_dir().display().to_string(), 40)
                    ),
                    dim,
                ),
            ],
            ThemeRow::Reload => vec![
                Span::raw("Read theme files again"),
                Span::styled("  after editing them by hand", dim),
            ],
            ThemeRow::Color(slot) => {
                let c = *slot.get(&src);
                vec![
                    Span::styled("████ ", Style::new().fg(*slot.get(&t))),
                    Span::styled(format!("{:<11}", slot.key()), Style::new().fg(t.white)),
                    Span::raw(format!("{:<9}", crate::theme::format_color(c))),
                    Span::styled(format!(" {}", slot.about()), dim),
                ]
            }
            ThemeRow::Rename => vec![Span::raw("Rename…")],
            ThemeRow::Delete => vec![Span::styled(
                "Delete this theme…",
                Style::new().fg(t.danger),
            )],
        };
        let is_sel = k == sel && app.modal.is_none() && row.selectable();
        let style = if is_sel {
            Style::new().bg(t.select_bg).fg(t.fg).add_modifier(BOLD)
        } else {
            Style::new().fg(t.fg)
        };
        let mut line = vec![Span::styled(
            if is_sel { "▶ " } else { "  " },
            Style::new().fg(t.accent),
        )];
        line.extend(spans);
        rw(f, Paragraph::new(Line::from(line)).style(style), r);
        if row.selectable() {
            app.hits.push((r, Hit::ThemeRow(k)));
        }
    }
    rw(
        f,
        Paragraph::new(Span::styled(
            "Custom themes are .theme files in the themes folder; each line is a colour: #rrggbb, a terminal colour name (red, bright-blue, default) or 0–255. Missing colours come from \"base = <built-in theme>\".",
            dim,
        ))
        .wrap(Wrap { trim: true }),
        help_area,
    );
    if preview_w > 0 {
        draw_theme_preview(f, &t, preview_col);
    }
}

/// A small mock-up of the launcher in theme `t`.
fn draw_theme_preview(f: &mut Frame, t: &Theme, area: Rect) {
    fill(f, area, Style::new().bg(t.bg).fg(t.fg));
    let mut y = area.y;
    let line = |f: &mut Frame, y: u16, l: Line<'static>, style: Style| {
        if y < area.bottom() {
            rw(
                f,
                Paragraph::new(l).style(style),
                Rect::new(area.x, y, area.width, 1),
            );
        }
    };
    line(
        f,
        y,
        Line::from(vec![
            Span::styled(" play_killer ", Style::new().fg(t.white).add_modifier(BOLD)),
            Span::styled(" PREVIEW", Style::new().fg(t.dim)),
        ]),
        Style::new().bg(t.dark),
    );
    y += 2;
    let tile_w = 18.min(area.width / 2);
    for (i, name) in ["Selected", "Game"].iter().enumerate() {
        let r = Rect::new(area.x + 1 + i as u16 * (tile_w + 1), y, tile_w, 5);
        if r.right() > area.right() || r.bottom() > area.bottom() {
            continue;
        }
        let border = if i == 0 { t.accent } else { t.border };
        let b = Block::bordered()
            .border_style(Style::new().fg(border))
            .style(Style::new().bg(t.surface));
        let inner = b.inner(r);
        rw(f, b, r);
        rw(
            f,
            Paragraph::new(vec![
                Line::from(Span::styled(
                    name.to_string(),
                    Style::new()
                        .fg(if i == 0 { t.bright } else { t.fg })
                        .add_modifier(BOLD),
                )),
                Line::from(Span::styled("Proton", Style::new().fg(t.dim))),
            ]),
            inner,
        );
    }
    y += 6;
    let rows: [(&str, bool); 3] = [
        ("Library row", false),
        ("Selected row", true),
        ("Another row", false),
    ];
    for (text, s) in rows {
        let style = if s {
            Style::new().bg(t.select_bg).fg(t.fg).add_modifier(BOLD)
        } else {
            Style::new().fg(t.fg)
        };
        line(
            f,
            y,
            Line::from(vec![
                Span::styled(if s { "▶ " } else { "  " }, Style::new().fg(t.accent)),
                Span::raw(text),
            ]),
            style,
        );
        y += 1;
    }
    y += 1;
    if y + 3 <= area.bottom() {
        button_block(
            f,
            Rect::new(area.x + 1, y, 14.min(area.width), 3),
            "▶  PLAY",
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD),
            false,
            t,
        );
    }
    y += 4;
    for l in [
        Line::from(Span::styled("Highlighted text", Style::new().fg(t.white))),
        Line::from(Span::styled("A hint or label", Style::new().fg(t.dim))),
        Line::from(Span::styled("Disabled / faint", Style::new().fg(t.line))),
        Line::from(Span::styled(
            "✖ Something went wrong",
            Style::new().fg(t.danger),
        )),
        Line::from(Span::styled("● Running", Style::new().fg(t.ok))),
    ] {
        line(f, y, l, Style::new());
        y += 1;
    }
    if y < area.bottom() {
        let sr = Rect::new(area.x, area.bottom() - 1, area.width, 1);
        rw(
            f,
            Paragraph::new(Span::styled(" status bar ", Style::new().fg(t.white)))
                .style(Style::new().bg(t.dark)),
            sr,
        );
    }
}

// ------------------------------------------------------------------ add / edit form

fn draw_form(f: &mut Frame, app: &mut App, body: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    let w = body.width.min(if ten { 120 } else { 100 });
    let panel_rect = Rect::new(body.x + (body.width - w) / 2, body.y, w, body.height);
    let form = app.form.clone();
    let editing = form.editing.is_some();
    let title = if editing {
        " Edit Game "
    } else {
        " Add Game / Application "
    };
    let block = panel(&t, title.into());
    let inner = block.inner(panel_rect).inner(Margin {
        horizontal: 2,
        vertical: 1,
    });
    rw(f, block, panel_rect);

    let rh: u16 = if ten { 3 } else { 1 };
    let step: u16 = if ten { 3 } else { 2 };
    let label_w: u16 = if ten { 22 } else { 16 };
    let native = app.form_native();
    let rows: Vec<usize> = app
        .form_rows()
        .into_iter()
        .filter(|&i| i != F_SAVE && i != F_CANCEL)
        .collect();
    let avail = inner.height.saturating_sub(rh + 3);
    let fit = (avail / step).max(1) as usize;
    let focus_pos = rows
        .iter()
        .position(|&i| i == form.focus)
        .unwrap_or(rows.len());
    let start = if focus_pos < rows.len() && focus_pos >= fit {
        focus_pos + 1 - fit
    } else {
        0
    };

    let runner_label = app
        .runners
        .get(form.runner)
        .map(|r| {
            if r.compatible() {
                r.label()
            } else {
                format!(
                    "⚠ {} — built for {}, won't run on this PC",
                    r.label(),
                    r.arch.map(|a| a.label()).unwrap_or("?")
                )
            }
        })
        .unwrap_or_else(|| "Linux (native) — programs, AppImages and Flatpak apps".into());
    let auto_prefix = format!(
        "(auto) {}",
        app.paths
            .prefixes()
            .join(library::slug(if form.name.is_empty() {
                "game"
            } else {
                &form.name
            }))
            .display()
    );

    let mut y = inner.y;
    for &i in rows.iter().skip(start).take(fit) {
        let focused = form.focus == i && app.modal.is_none();
        let (label, value, placeholder) = match i {
            F_NAME => (
                "Name",
                form.name.clone(),
                "taken from the file name if left empty",
            ),
            F_TYPE => (
                "Type",
                if form.installer {
                    "◀ Installer (runs setup, then pick the game) ▶".into()
                } else {
                    "◀ Executable (already installed) ▶".into()
                },
                "",
            ),
            F_PATH if native => (
                "Program",
                form.path.clone(),
                "Enter: pick an installed emulator / Flatpak app, or browse",
            ),
            F_PATH => (
                if form.installer {
                    "Installer"
                } else {
                    "Executable"
                },
                form.path.clone(),
                "press Enter to browse for an .exe / .msi",
            ),
            F_RUNNER => ("Runner", format!("◀ {} ▶", runner_label), ""),
            F_ROM => (
                "Game file",
                form.rom.clone(),
                "Enter: pick a disc image or ROM — empty opens the emulator itself",
            ),
            F_SCAN => (
                "Many games",
                String::new(),
                "Enter: add every game in a folder, one entry each",
            ),
            F_PREFIX => ("Prefix", form.prefix.clone(), auto_prefix.as_str()),
            F_ARGS => ("Arguments", form.args.clone(), "optional launch arguments"),
            F_DESC => (
                "Description",
                form.description.clone(),
                "optional short description",
            ),
            F_ICON => (
                "Icon image",
                form.icon.clone(),
                "optional .png/.jpg/.ico — Enter to browse",
            ),
            F_CATS => (
                "Categories",
                form.categories.join(", "),
                "none — press Enter to choose or create",
            ),
            _ => ("", String::new(), ""),
        };
        let row = Rect::new(inner.x, y, inner.width, rh);
        let lab_style = if focused {
            Style::new().fg(t.accent).add_modifier(BOLD)
        } else {
            Style::new().fg(t.dim)
        };
        let ly = y + (rh - 1) / 2;
        rw(
            f,
            Paragraph::new(Span::styled(
                format!("{}{}", if focused { "▸ " } else { "  " }, label),
                lab_style,
            )),
            Rect::new(inner.x, ly, label_w, 1),
        );
        let vx = inner.x + label_w;
        let vw = inner.width.saturating_sub(label_w);
        let vrect = Rect::new(vx, y, vw, rh);
        let box_style = Style::new()
            .bg(if focused { t.select_bg } else { t.surface })
            .fg(t.fg);
        let text_w = vw.saturating_sub(if ten { 4 } else { 2 }) as usize;
        let shown: Line = if value.is_empty() {
            Line::from(vec![
                Span::styled(
                    if focused && Form::is_text(i) {
                        "▏"
                    } else {
                        ""
                    },
                    Style::new().fg(t.accent),
                ),
                Span::styled(
                    truncate(placeholder, text_w),
                    Style::new().fg(t.dim).add_modifier(Modifier::ITALIC),
                ),
            ])
        } else if focused && Form::is_text(i) {
            Line::from(vec![
                Span::raw(truncate_left(&value, text_w.saturating_sub(1))),
                Span::styled("▏", Style::new().fg(t.accent)),
            ])
        } else {
            Line::from(truncate_left(&value, text_w))
        };
        if ten {
            let b = Block::bordered()
                .border_type(if focused {
                    BorderType::Thick
                } else {
                    BorderType::Plain
                })
                .border_style(Style::new().fg(if focused { t.accent } else { t.border }))
                .style(box_style);
            let vi = b.inner(vrect);
            rw(f, b, vrect);
            rw(
                f,
                Paragraph::new(shown),
                vi.inner(Margin {
                    horizontal: 1,
                    vertical: 0,
                }),
            );
        } else {
            rw(
                f,
                Paragraph::new(shown)
                    .style(box_style)
                    .block(Block::new().padding(ratatui::widgets::Padding::horizontal(1))),
                vrect,
            );
        }
        app.hits.push((row, Hit::FormRow(i)));
        y += step;
    }

    // Save / Cancel
    let by = (y + 1).min(inner.bottom().saturating_sub(3));
    let save_label = if editing {
        "Save changes"
    } else if form.installer {
        "Run installer"
    } else {
        "Add to library"
    };
    let bw: u16 = if ten { 26 } else { 20 };
    let save = Rect::new(inner.x + label_w, by, bw, 3);
    let cancel = Rect::new(save.right() + 2, by, bw.min(14), 3);
    if save.bottom() <= inner.bottom() {
        button_block(
            f,
            save,
            save_label,
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD),
            form.focus == F_SAVE && app.modal.is_none(),
            &t,
        );
        button_block(
            f,
            cancel,
            "Cancel",
            Style::new().bg(t.surface).fg(t.fg),
            form.focus == F_CANCEL && app.modal.is_none(),
            &t,
        );
        app.hits.push((save, Hit::FormRow(F_SAVE)));
        app.hits.push((cancel, Hit::FormRow(F_CANCEL)));
        if form.installer && !editing && cancel.right() + 4 < inner.right() {
            let hx = cancel.right() + 3;
            rw(f,
                Paragraph::new(Span::styled(
                    "The installer runs in its own prefix. When it closes you choose which installed .exe to launch.",
                    Style::new().fg(t.dim),
                ))
                .wrap(Wrap { trim: true }),
                Rect::new(hx, by, inner.right() - hx, 3),
            );
        }
    }
}

// ------------------------------------------------------------------ proton downloads

fn tabs(f: &mut Frame, app: &mut App, area: Rect, labels: &[String], active: usize) {
    let t = app.theme;
    let ten = app.tenfoot();
    let mut x = area.x;
    for (i, l) in labels.iter().enumerate() {
        let w = l.chars().count() as u16 + if ten { 4 } else { 2 };
        if x + w > area.right() {
            break;
        }
        let r = Rect::new(x, area.y, w, area.height);
        let st = if i == active {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else {
            Style::new().bg(t.dark).fg(t.white)
        };
        if ten {
            button_block(f, r, l, st, i == active, &t);
        } else {
            rw(f, Paragraph::new(Span::styled(format!(" {} ", l), st)), r);
        }
        app.hits.push((r, Hit::Tab(i)));
        x += w + 1;
    }
}

/// A list split into sections: entries for this PC's CPU, then entries for other CPUs.
/// `compatible[i]` says which section item i belongs to (items must already be ordered that way).
#[allow(clippy::too_many_arguments)]
fn draw_grouped_list(
    f: &mut Frame,
    app: &mut App,
    area: Rect,
    items: Vec<Line<'static>>,
    compatible: &[bool],
    sel: usize,
    focused: bool,
    other_label: &str,
) {
    let t = app.theme;
    let mut display: Vec<Line<'static>> = Vec::new();
    let mut map: Vec<Option<usize>> = Vec::new();
    let header = |text: String, color: Color| {
        Line::from(Span::styled(
            text,
            Style::new().fg(color).add_modifier(BOLD),
        ))
    };
    let n_ok = compatible.iter().filter(|c| **c).count();
    for (i, item) in items.into_iter().enumerate() {
        if i == 0 && compatible.first() == Some(&true) {
            display.push(header(
                format!(
                    "── {} · this PC ({}) ──",
                    crate::runners::Arch::host_label(),
                    n_ok
                ),
                t.ok,
            ));
            map.push(None);
        }
        if !compatible[i] && (i == 0 || compatible[i - 1]) {
            display.push(header(
                format!(
                    "── {} — won't run on this PC ({}) ──",
                    other_label,
                    compatible.len() - n_ok
                ),
                t.danger,
            ));
            map.push(None);
        }
        display.push(item);
        map.push(Some(i));
    }
    let dsel = map.iter().position(|m| *m == Some(sel)).unwrap_or(0);
    let first_hit = app.hits.len();
    draw_list(f, app, area, &display, dsel, focused);
    // Translate row hits back to item indices; headers aren't clickable.
    let mut i = first_hit;
    while i < app.hits.len() {
        if let Hit::ListRow(k) = app.hits[i].1 {
            match map.get(k).copied().flatten() {
                Some(real) => app.hits[i].1 = Hit::ListRow(real),
                None => {
                    app.hits.remove(i);
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn draw_list(
    f: &mut Frame,
    app: &mut App,
    area: Rect,
    items: &[Line<'static>],
    sel: usize,
    focused: bool,
) {
    let t = app.theme;
    let rh: u16 = if app.tenfoot() { 2 } else { 1 };
    if area.height < rh || items.is_empty() {
        return;
    }
    let vis = (area.height / rh) as usize;
    let start = if sel >= vis { sel + 1 - vis } else { 0 };
    for (k, line) in items.iter().enumerate().skip(start).take(vis) {
        let r = Rect::new(area.x, area.y + (k - start) as u16 * rh, area.width, rh);
        let is_sel = k == sel && focused;
        let style = if is_sel {
            Style::new().bg(t.select_bg).fg(t.fg).add_modifier(BOLD)
        } else {
            Style::new().fg(t.fg)
        };
        let mut spans = vec![Span::styled(
            if is_sel { "▶ " } else { "  " },
            Style::new().fg(t.accent),
        )];
        spans.extend(line.spans.iter().cloned());
        rw(f, Paragraph::new(Line::from(spans)).style(style), r);
        app.hits.push((r, Hit::ListRow(k)));
    }
    if items.len() > vis {
        let s = format!(" {}/{} ", sel + 1, items.len());
        let w = s.chars().count() as u16;
        rw(
            f,
            Paragraph::new(Span::styled(s, Style::new().fg(t.dim))),
            Rect::new(
                area.right().saturating_sub(w),
                area.bottom().saturating_sub(1),
                w,
                1,
            ),
        );
    }
}

fn draw_proton(f: &mut Frame, app: &mut App, body: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    let block = panel(&t, " Wine & Proton ".into());
    let inner = block.inner(body).inner(Margin {
        horizontal: 1,
        vertical: 0,
    });
    rw(f, block, body);
    let jobs: Vec<Job> = app
        .jobs
        .iter()
        .filter_map(|j| j.lock().ok().map(|g| g.clone()))
        .collect();
    let prog_h = progress_height(app, &jobs);
    let [tab_area, info_area, list_area, prog_area] = Layout::vertical([
        Constraint::Length(if ten { 3 } else { 1 }),
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(prog_h),
    ])
    .areas(inner);

    let tab_ids = app.proton_tabs();
    let labels: Vec<String> = tab_ids
        .iter()
        .map(|&i| match SOURCES.get(i) {
            Some(s) => format!("{} ({})", s.name, s.kind.label()),
            None => format!("Installed ({})", app.runners.len()),
        })
        .collect();
    let tab = app.proton.tab;
    let active = tab_ids.iter().position(|t| *t == tab).unwrap_or(0);
    tabs(f, app, tab_area, &labels, active);
    if tab == INSTALLED_TAB {
        draw_installed_runners(f, app, info_area, list_area);
        if prog_h > 0 {
            draw_progress(f, app, prog_area, &jobs);
        }
        return;
    }
    let src = &SOURCES[tab];
    let dest = match src.kind {
        crate::runners::RunnerKind::Proton => app.paths.runners_proton(),
        crate::runners::RunnerKind::Wine | crate::runners::RunnerKind::Native => {
            app.paths.runners_wine()
        }
    };
    rw(
        f,
        Paragraph::new(Span::styled(
            format!("github.com/{}  →  {}", src.repo, dest.display()),
            Style::new().fg(t.dim),
        )),
        Rect::new(info_area.x, info_area.y + 1, info_area.width, 1),
    );

    let loading = app.proton.fetching[tab];
    match &app.proton.lists[tab] {
        _ if loading && app.proton_assets().is_empty() => {
            rw(
                f,
                Paragraph::new(Span::styled(
                    "Fetching releases from GitHub…",
                    Style::new().fg(t.dim),
                )),
                list_area,
            );
        }
        Some(Err(e)) => {
            rw(
                f,
                Paragraph::new(vec![
                    Line::from(Span::styled(
                        format!("Could not load releases: {}", e),
                        Style::new().fg(t.danger),
                    )),
                    Line::from(Span::styled("Press R to retry.", Style::new().fg(t.dim))),
                ])
                .wrap(Wrap { trim: true }),
                list_area,
            );
        }
        None => {}
        Some(Ok(_)) => {
            let assets = app.proton_assets();
            let name_w = (list_area.width as usize).saturating_sub(48).clamp(20, 60);
            let items: Vec<Line<'static>> = assets
                .iter()
                .map(|a| {
                    let stem = a
                        .name
                        .trim_end_matches(".tar.gz")
                        .trim_end_matches(".tar.xz");
                    let status: Span<'static> = if app.installed.contains_key(&a.name) {
                        Span::styled("✓ Installed", Style::new().fg(t.ok).add_modifier(BOLD))
                    } else if let Some(j) = app.job_for(&a.name) {
                        match j.stage {
                            Stage::Downloading => Span::styled(
                                format!("↓ {:.0}%", j.ratio() * 100.0),
                                Style::new().fg(t.accent),
                            ),
                            Stage::Extracting => {
                                Span::styled("Extracting…", Style::new().fg(t.accent))
                            }
                            Stage::Done => Span::styled("✓ Installed", Style::new().fg(t.ok)),
                            Stage::Failed(_) => Span::styled("✗ Failed", Style::new().fg(t.danger)),
                        }
                    } else {
                        Span::raw("")
                    };
                    let arch = a.arch();
                    Line::from(vec![
                        Span::raw(format!("{:<w$} ", truncate(stem, name_w), w = name_w)),
                        Span::styled(
                            format!("{:<8}", arch.label()),
                            Style::new().fg(if arch.runs_here() { t.dim } else { t.danger }),
                        ),
                        Span::styled(
                            format!(
                                "{:>10}  {:<10}  ",
                                downloads::human_size(a.size),
                                a.published
                            ),
                            Style::new().fg(t.dim),
                        ),
                        status,
                    ])
                })
                .collect();
            if items.is_empty() {
                rw(
                    f,
                    Paragraph::new(Span::styled(
                        "No downloadable builds found.",
                        Style::new().fg(t.dim),
                    )),
                    list_area,
                );
            }
            let compatible: Vec<bool> = assets.iter().map(|a| a.arch().runs_here()).collect();
            let sel = app.proton.sel.min(items.len().saturating_sub(1));
            draw_grouped_list(
                f,
                app,
                list_area,
                items,
                &compatible,
                sel,
                app.modal.is_none(),
                "Other CPUs (e.g. ARM64)",
            );
        }
    }
    if prog_h > 0 {
        draw_progress(f, app, prog_area, &jobs);
    }
}

/// "Installed" tab: every Wine/Proton play_killer can find, with size, users and removal.
fn draw_installed_runners(f: &mut Frame, app: &mut App, info_area: Rect, list_area: Rect) {
    let t = app.theme;
    let removing = app.removing_runner.clone();
    rw(
        f,
        Paragraph::new(Span::styled(
            match &removing {
                Some(n) => format!("Removing {}…", n),
                None => "Every Wine/Proton build play_killer found · Enter/X/Del removes the selected one · R rescans".into(),
            },
            Style::new().fg(if removing.is_some() { t.accent } else { t.dim }),
        )),
        Rect::new(info_area.x, info_area.y + 1, info_area.width, 1),
    );
    if app.runners.is_empty() {
        rw(
            f,
            Paragraph::new(Span::styled(
                format!(
                    "No Wine or Proton found. Install Wine ({}) or turn on Proton downloads in ⚙ Options.",
                    crate::distro::install(&[crate::distro::Pkg::Wine])
                ),
                Style::new().fg(t.dim),
            ))
            .wrap(Wrap { trim: true }),
            list_area,
        );
        return;
    }
    let [list, _, detail] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(3),
    ])
    .areas(list_area);
    let name_w = (list.width as usize).saturating_sub(60).clamp(16, 48);
    let runners = app.runners.clone();
    let items: Vec<Line<'static>> = runners
        .iter()
        .map(|r| {
            let size = match (&r.base, app.runner_sizes.get(&r.root)) {
                (None, _) => "—".to_string(),
                (_, Some(b)) => downloads::human_size(*b),
                (_, None) => "…".to_string(),
            };
            let users = app.games_using(r).len();
            let used = match users {
                0 => Span::styled("unused", Style::new().fg(t.dim)),
                1 => Span::styled("1 game", Style::new().fg(t.ok)),
                n => Span::styled(format!("{} games", n), Style::new().fg(t.ok)),
            };
            let arch = r.arch.map(|a| a.label()).unwrap_or("?");
            Line::from(vec![
                Span::raw(format!("{:<w$} ", truncate(&r.name, name_w), w = name_w)),
                Span::styled(format!("{:<7}", r.kind.label()), Style::new().fg(t.dim)),
                Span::styled(
                    format!("{:<8}", arch),
                    Style::new().fg(if r.compatible() { t.dim } else { t.danger }),
                ),
                Span::styled(
                    format!("{:<13}{:>9}  ", r.source, size),
                    Style::new().fg(t.dim),
                ),
                used,
            ])
        })
        .collect();
    let sel = app.proton.sel.min(items.len().saturating_sub(1));
    let compatible: Vec<bool> = runners.iter().map(|r| r.compatible()).collect();
    draw_grouped_list(
        f,
        app,
        list,
        items,
        &compatible,
        sel,
        app.modal.is_none(),
        "Built for another CPU",
    );
    if let Some(r) = runners.get(sel) {
        let users = app.games_using(r);
        let status = match crate::runners::removable_root(r) {
            Ok(_) if !r.compatible() => Span::styled(
                format!(
                    "Built for {} — can't run on this PC. Remove it with Enter/X/Del.",
                    r.arch.map(|a| a.long_label()).unwrap_or("?")
                ),
                Style::new().fg(t.danger).add_modifier(BOLD),
            ),
            Ok(_) => Span::styled("Removable (Enter/X/Del)", Style::new().fg(t.ok)),
            Err(why) => Span::styled(
                format!("Can't be removed here: {}", why),
                Style::new().fg(t.dim),
            ),
        };
        rw(
            f,
            Paragraph::new(vec![
                Line::from(vec![
                    Span::styled("Path:  ", Style::new().fg(t.dim)),
                    Span::raw(truncate_left(
                        &r.root.display().to_string(),
                        detail.width as usize - 8,
                    )),
                ]),
                Line::from(vec![
                    Span::styled("Used by: ", Style::new().fg(t.dim)),
                    Span::raw(if users.is_empty() {
                        "no games".to_string()
                    } else {
                        truncate(&users.join(", "), detail.width as usize - 10)
                    }),
                ]),
                Line::from(status),
            ]),
            detail,
        );
    }
}

// ------------------------------------------------------------------ SteamGridDB covers

fn draw_covers(f: &mut Frame, app: &mut App, body: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    let Some(c) = app.covers.as_ref() else { return };
    let game_name = app
        .library
        .get(&c.game_id)
        .map(|g| g.name.clone())
        .unwrap_or_default();
    let stage = c.stage;
    let kind = c.kind;
    let loading = c.loading;
    let applying = c.applying;
    let error = c.error.clone();
    let term = c.term.clone();
    let chosen = c.chosen.as_ref().map(|g| g.name.clone());
    let (items, sel): (Vec<Line<'static>>, usize) = match stage {
        CoverStage::Games => (
            c.games
                .iter()
                .map(|g| {
                    Line::from(vec![
                        Span::raw(g.name.clone()),
                        Span::styled(
                            g.year
                                .as_ref()
                                .map(|y| format!("  ({})", y))
                                .unwrap_or_default(),
                            Style::new().fg(t.dim),
                        ),
                    ])
                })
                .collect(),
            c.game_sel,
        ),
        CoverStage::Images => (
            c.images
                .iter()
                .enumerate()
                .map(|(i, im)| {
                    Line::from(vec![
                        Span::raw(format!("#{:<3} {}×{}  ", i + 1, im.width, im.height)),
                        Span::styled(
                            format!("{} · by {}", im.style, im.author),
                            Style::new().fg(t.dim),
                        ),
                    ])
                })
                .collect(),
            c.sel,
        ),
    };

    let block = panel(&t, format!(" Customize cover · {} ", game_name));
    let inner = block.inner(body).inner(Margin {
        horizontal: 1,
        vertical: 0,
    });
    rw(f, block, body);
    let [tab_area, info_area, content] = Layout::vertical([
        Constraint::Length(if ten { 3 } else { 1 }),
        Constraint::Length(2),
        Constraint::Min(3),
    ])
    .areas(inner);
    let labels = vec![
        ImageKind::Cover.label().to_string(),
        ImageKind::Icon.label().to_string(),
    ];
    tabs(
        f,
        app,
        tab_area,
        &labels,
        if kind == ImageKind::Cover { 0 } else { 1 },
    );
    let info = match (stage, &chosen) {
        (CoverStage::Images, Some(n)) => format!(
            "SteamGridDB: {}   ·   search \"{}\" (press / to change)",
            n, term
        ),
        _ => format!(
            "Search \"{}\" — pick the matching game (press / to change the search)",
            term
        ),
    };
    rw(
        f,
        Paragraph::new(Span::styled(info, Style::new().fg(t.dim))),
        Rect::new(info_area.x, info_area.y + 1, info_area.width, 1),
    );

    let [list_area, _, preview_area] = Layout::horizontal([
        Constraint::Percentage(45),
        Constraint::Length(2),
        Constraint::Min(10),
    ])
    .areas(content);
    if loading {
        rw(
            f,
            Paragraph::new(Span::styled(
                "Talking to SteamGridDB…",
                Style::new().fg(t.dim),
            )),
            list_area,
        );
    } else if let Some(e) = error {
        rw(
            f,
            Paragraph::new(Span::styled(e, Style::new().fg(t.danger))).wrap(Wrap { trim: true }),
            list_area,
        );
    } else {
        draw_list(f, app, list_area, &items, sel, app.modal.is_none());
    }

    if stage == CoverStage::Images && !items.is_empty() {
        let (pw, ph) = match kind {
            ImageKind::Cover => {
                let w = preview_area
                    .width
                    .min((preview_area.height as f32 / 0.75) as u16);
                (w, ((w as f32) * 0.75) as u16)
            }
            ImageKind::Icon => {
                let h = preview_area.height.min(preview_area.width / 2).min(20);
                (h * 2, h)
            }
        };
        let rect = Rect::new(preview_area.x, preview_area.y, pw, ph.max(1));
        match app.current_thumb() {
            Some(p) => draw_picture(f, app, rect, Some(p), &game_name, true),
            None => rw(
                f,
                Paragraph::new(Span::styled("Loading preview…", Style::new().fg(t.dim))),
                rect,
            ),
        }
        if applying {
            rw(
                f,
                Paragraph::new(Span::styled(
                    "Downloading full image…",
                    Style::new().fg(t.accent).add_modifier(BOLD),
                )),
                Rect::new(
                    preview_area.x,
                    rect.bottom().min(preview_area.bottom().saturating_sub(1)),
                    preview_area.width,
                    1,
                ),
            );
        }
    }
}

// ------------------------------------------------------------------ controls (Options › Controls)

fn draw_controls(f: &mut Frame, app: &mut App, body: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    let title = if app.ctl_tab == 0 {
        format!(
            " Controls · preset: {}{} ",
            app.controls.preset,
            if app.controls.modified {
                " (modified)"
            } else {
                ""
            }
        )
    } else {
        format!(" Controls · in-game profile: {} ", app.ig_target_name())
    };
    let block = panel(&t, title);
    let inner = block.inner(body).inner(Margin {
        horizontal: 1,
        vertical: 0,
    });
    rw(f, block, body);

    // Top-level tabs: launcher menu controls vs in-game controls.
    let tab_h = if ten { 3 } else { 1 };
    let [tab_row, _, rest] = Layout::vertical([
        Constraint::Length(tab_h),
        Constraint::Length(1),
        Constraint::Min(3),
    ])
    .areas(inner);
    let labels = vec![
        "Launcher menu".to_string(),
        "In-game (per game)".to_string(),
    ];
    let tab = app.ctl_tab;
    tabs(f, app, tab_row, &labels, tab);
    for h in app.hits.iter_mut().rev().take(2) {
        if let Hit::Tab(i) = h.1 {
            h.1 = Hit::CtlTab(i);
        }
    }
    let hint = if ten {
        "(LB)/(RB) switch tab"
    } else {
        "[ ] or LB/RB switch tab"
    };
    let hw = hint.chars().count() as u16;
    if tab_row.width > hw + 50 {
        rw(
            f,
            Paragraph::new(Span::styled(hint, Style::new().fg(t.dim))),
            Rect::new(tab_row.right() - hw, tab_row.y + tab_h / 2, hw, 1),
        );
    }
    if app.ctl_tab == 1 {
        return draw_ingame(f, app, rest);
    }
    let inner = rest;

    // Wide terminals show the table and side panels together; narrow ones show one at a
    // time (Tab switches to the settings page).
    let wide = inner.width >= 122;
    let on_settings = matches!(app.ctl_focus, CtlFocus::Tune(_));
    let [bar, main] = Layout::vertical([Constraint::Length(3), Constraint::Min(3)]).areas(inner);
    let (table, side) = if wide {
        let [a, _, b] = Layout::horizontal([
            Constraint::Min(60),
            Constraint::Length(1),
            Constraint::Length(46),
        ])
        .areas(main);
        (Some(a), Some(b))
    } else if on_settings {
        (None, Some(main))
    } else {
        (Some(main), None)
    };

    // preset bar
    let mut x = bar.x;
    for (i, label) in CTL_BAR.iter().enumerate() {
        let label = if i == 0 {
            format!("Presets: {} ▾", truncate(&app.controls.preset, 18))
        } else {
            label.to_string()
        };
        let w = label.chars().count() as u16 + 6;
        let r = Rect::new(x, bar.y, w, 3);
        let focused = app.ctl_focus == CtlFocus::Bar(i) && app.modal.is_none();
        let style = if focused {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else {
            Style::new().bg(t.surface).fg(t.fg)
        };
        if x + w <= bar.right() {
            button_block(f, r, &label, style, focused, &t);
            app.hits.push((r, Hit::CtlBar(i)));
        }
        x += w + 1;
    }

    if !wide {
        let hint = if on_settings {
            "Tab ▸ button mapping"
        } else {
            "Tab ▸ controller settings & live input"
        };
        let w = hint.chars().count() as u16;
        if x + w + 2 <= bar.right() {
            rw(
                f,
                Paragraph::new(Span::styled(hint, Style::new().fg(t.dim))),
                Rect::new(bar.right() - w, bar.y + 1, w, 1),
            );
        }
    }
    if let Some(table) = table {
        draw_binding_table(f, app, table, ten);
    }
    if let Some(side) = side {
        draw_controls_side(f, app, side);
    }
}

fn draw_binding_table(f: &mut Frame, app: &mut App, area: Rect, ten: bool) {
    let t = app.theme;
    if area.height < 3 {
        return;
    }
    let group_w: u16 = if area.width >= 100 { 10 } else { 0 };
    let label_w: u16 = 15;
    let rest = area.width.saturating_sub(group_w + label_w);
    let key_w = (rest / 7).clamp(7, 12);
    let pad_w = ((rest.saturating_sub(key_w * KEY_SLOTS as u16)) / 3).clamp(8, 19);
    let col_x = |c: usize| -> (u16, u16) {
        let base = area.x + group_w + label_w;
        if c < KEY_SLOTS {
            (base + c as u16 * key_w, key_w)
        } else {
            (
                base + KEY_SLOTS as u16 * key_w + (c - KEY_SLOTS) as u16 * pad_w,
                pad_w,
            )
        }
    };
    // header
    let hdr = Style::new().fg(t.accent).add_modifier(BOLD);
    rw(
        f,
        Paragraph::new(Span::styled("Command", hdr)),
        Rect::new(area.x + group_w, area.y, label_w, 1),
    );
    for c in 0..CTL_COLS {
        let (x, w) = col_x(c);
        let name = if c < KEY_SLOTS {
            format!("Key {}", c + 1)
        } else {
            format!("Controller {}", c - KEY_SLOTS + 1)
        };
        rw(
            f,
            Paragraph::new(Span::styled(truncate(&name, w as usize - 1), hdr)),
            Rect::new(x, area.y, w, 1),
        );
    }

    let rh: u16 = if ten { 2 } else { 1 };
    let vis = ((area.height - 1) / rh).max(1) as usize;
    let focus_row = match app.ctl_focus {
        CtlFocus::Table(r, _) => r,
        _ => 0,
    };
    let start = if focus_row >= vis {
        focus_row + 1 - vis
    } else {
        0
    };
    let blink = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() / 400)
        .unwrap_or(0))
    .is_multiple_of(2);
    for (row, b) in Bind::ALL.iter().enumerate().skip(start).take(vis) {
        let y = area.y + 1 + (row - start) as u16 * rh;
        let slots = app.controls.slots(*b);
        let row_focus = matches!(app.ctl_focus, CtlFocus::Table(r, _) if r == row);
        if group_w > 0 && (row == 0 || Bind::ALL[row - 1].group() != b.group()) {
            rw(
                f,
                Paragraph::new(Span::styled(b.group(), Style::new().fg(t.dim))),
                Rect::new(area.x, y, group_w, 1),
            );
        }
        rw(
            f,
            Paragraph::new(Span::styled(
                b.label(),
                if row_focus {
                    Style::new().fg(t.fg).add_modifier(BOLD)
                } else {
                    Style::new().fg(t.fg)
                },
            )),
            Rect::new(area.x + group_w, y, label_w, 1),
        );
        for c in 0..CTL_COLS {
            let (x, w) = col_x(c);
            let cell = Rect::new(x, y, w.saturating_sub(1), rh);
            let focused = app.ctl_focus == CtlFocus::Table(row, c) && app.modal.is_none();
            let capturing = app
                .capture
                .map(|cp| cp.row == row && cp.col == c)
                .unwrap_or(false);
            let (text, mut style) = if capturing {
                let left = CAPTURE_SECS.saturating_sub(
                    app.capture
                        .map(|c| c.started.elapsed().as_secs())
                        .unwrap_or(0),
                );
                (
                    format!(
                        "{} {}s",
                        if c < KEY_SLOTS {
                            "press key"
                        } else {
                            "press btn"
                        },
                        left
                    ),
                    Style::new()
                        .bg(if blink { t.accent } else { t.select_bg })
                        .fg(t.accent_fg)
                        .add_modifier(BOLD),
                )
            } else if c < KEY_SLOTS {
                match &slots.keys[c] {
                    Some(k) => (controls::key_label(k), Style::new().bg(t.surface).fg(t.fg)),
                    None => ("—".into(), Style::new().bg(t.surface).fg(t.dim)),
                }
            } else {
                match slots.pad[c - KEY_SLOTS] {
                    Some(p) => (
                        p.label().to_string(),
                        Style::new()
                            .bg(t.surface)
                            .fg(if p.is_touch() { t.ok } else { t.fg }),
                    ),
                    None => ("—".into(), Style::new().bg(t.surface).fg(t.dim)),
                }
            };
            if focused && !capturing {
                style = Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD);
            }
            // Flash the cell whose input was just pressed (live feedback).
            let live = match (c < KEY_SLOTS, &app.last_pad, &app.last_key) {
                (false, Some((p, at)), _) => {
                    slots.pad[c - KEY_SLOTS] == Some(*p) && at.elapsed().as_millis() < 600
                }
                (true, _, Some((k, at))) => {
                    slots.keys[c].as_deref() == Some(k.as_str()) && at.elapsed().as_millis() < 600
                }
                _ => false,
            };
            if live && !focused && !capturing {
                style = Style::new().bg(t.ok).fg(Color::Black).add_modifier(BOLD);
            }
            rw(
                f,
                Paragraph::new(Span::raw(format!(
                    " {}",
                    truncate(&text, cell.width.saturating_sub(1) as usize)
                )))
                .style(style),
                cell,
            );
            app.hits.push((cell, Hit::CtlCell(row, c)));
        }
    }
    if Bind::ALL.len() > vis {
        let s = format!(" {}/{} ", focus_row + 1, Bind::ALL.len());
        let w = s.chars().count() as u16;
        rw(
            f,
            Paragraph::new(Span::styled(s, Style::new().fg(t.dim))),
            Rect::new(area.right().saturating_sub(w), area.y, w, 1),
        );
    }
}

fn draw_controls_side(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let st = app.pad_status.clone();
    let tune_h = TUNE_ROWS as u16 + 2;
    let guide_h = controls::REAR_GUIDE.len() as u16 + 3;
    let (dev_h, guide_h) = if area.height >= tune_h + guide_h + 8 {
        (area.height - tune_h - guide_h, guide_h)
    } else if area.height >= tune_h + 6 {
        (area.height - tune_h, 0)
    } else {
        (0, 0)
    };
    let tune_h = area.height.saturating_sub(dev_h + guide_h);
    let dev = Rect::new(area.x, area.y, area.width, dev_h);
    let tune = Rect::new(area.x, area.y + dev_h, area.width, tune_h);
    let guide = Rect::new(area.x, tune.bottom(), area.width, guide_h);

    // --- live controller view
    let b = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::new().fg(t.border))
        .title(Span::styled(
            " Controller · live input ",
            Style::new().fg(t.accent).add_modifier(BOLD),
        ));
    let di = b.inner(dev);
    rw(f, b, dev);
    let name = match (&st.name, &app.controller_info) {
        (Some(n), _) => n.clone(),
        (None, Some(info)) if info.starts_with("unavailable") => info.clone(),
        _ if !app.settings.controller => "Controller support is off (Options)".into(),
        _ => "No controller connected".into(),
    };
    let caps = format!(
        "{}{}{}{}",
        if st.backend.is_empty() {
            crate::controller::backend_name()
        } else {
            st.backend
        },
        match st.touchpads {
            0 => "",
            1 => " · touchpad",
            _ => " · 2 trackpads",
        },
        if st.has_paddles {
            " · rear paddles"
        } else {
            ""
        },
        if st.has_gyro { " · gyro" } else { "" }
    );
    let last = app
        .last_pad
        .filter(|(_, at)| at.elapsed().as_secs() < 3)
        .map(|(p, _)| {
            let target = app
                .controls
                .lookup_pad(p)
                .map(|b| format!(" → {}", b.label()))
                .unwrap_or_else(|| " (unbound)".into());
            format!("{}{}", p.label(), target)
        })
        .unwrap_or_else(|| "press anything…".into());
    let held: Vec<&str> = st.held.iter().map(|p| p.label()).collect();
    let lines = vec![
        Line::from(Span::styled(
            truncate(&name, di.width as usize),
            Style::new().fg(t.fg).add_modifier(BOLD),
        )),
        Line::from(Span::styled(caps, Style::new().fg(t.ok))),
        Line::from(vec![
            Span::styled("Last: ", Style::new().fg(t.dim)),
            Span::styled(last, Style::new().fg(t.accent)),
        ]),
        Line::from(vec![
            Span::styled("Held: ", Style::new().fg(t.dim)),
            Span::raw(if held.is_empty() {
                "—".to_string()
            } else {
                held.join(", ")
            }),
        ]),
    ];
    rw(
        f,
        Paragraph::new(lines).wrap(Wrap { trim: true }),
        Rect::new(di.x, di.y, di.width, 4.min(di.height)),
    );
    // touchpad diagram(s): one for DualSense/DS4, left + right for Steam Controller (2026) / Deck
    if di.height > 6 {
        let dual = st.touchpads >= 2 || st.fingers.iter().any(|f| f.0 == 1);
        let n: u16 = if dual { 2 } else { 1 };
        let ph = (di.height - 5).min(7);
        let pw = if dual {
            (di.width.saturating_sub(1) / 2).min(20)
        } else {
            di.width.min(30)
        };
        let total = pw * n + (n - 1);
        let x0 = di.x + (di.width.saturating_sub(total)) / 2;
        for pad in 0..n as usize {
            let pr = Rect::new(x0 + pad as u16 * (pw + 1), di.y + 4, pw, ph);
            let active = st.fingers.iter().any(|f| f.0 == pad);
            let title = match (dual, pad) {
                (false, _) => " touchpad ",
                (true, 0) => " left pad ",
                _ => " right pad ",
            };
            let blk = Block::bordered()
                .border_type(BorderType::Plain)
                .border_style(Style::new().fg(if active { t.accent } else { t.border }))
                .title(Span::styled(title, Style::new().fg(t.dim)));
            let pin = blk.inner(pr);
            rw(f, blk, pr);
            if pin.width < 2 || pin.height == 0 {
                continue;
            }
            if pad == 0 && app.controls.tuning.touch_split {
                for y in pin.y..pin.bottom() {
                    rw(
                        f,
                        Paragraph::new(Span::styled("┆", Style::new().fg(t.border))),
                        Rect::new(pin.x + pin.width / 2, y, 1, 1),
                    );
                }
            }
            for (_, fx, fy) in st.fingers.iter().filter(|f| f.0 == pad) {
                let x = pin.x + ((fx.clamp(0.0, 0.999)) * pin.width as f32) as u16;
                let y = pin.y + ((fy.clamp(0.0, 0.999)) * pin.height as f32) as u16;
                rw(
                    f,
                    Paragraph::new(Span::styled("●", Style::new().fg(t.ok).add_modifier(BOLD))),
                    Rect::new(x, y, 1, 1),
                );
            }
        }
    }

    // --- tuning
    let focused_zone = matches!(app.ctl_focus, CtlFocus::Tune(_));
    let b = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::new().fg(if focused_zone { t.accent } else { t.border }))
        .title(Span::styled(
            " Sticks · triggers · touchpad ",
            Style::new().fg(t.accent).add_modifier(BOLD),
        ));
    let ti = b.inner(tune);
    rw(f, b, tune);
    for (i, (label, value)) in app.tuning_rows().into_iter().enumerate() {
        let y = ti.y + i as u16;
        if y >= ti.bottom() {
            break;
        }
        let sel = app.ctl_focus == CtlFocus::Tune(i) && app.modal.is_none();
        let r = Rect::new(ti.x, y, ti.width, 1);
        let style = if sel {
            Style::new().bg(t.select_bg).fg(t.fg).add_modifier(BOLD)
        } else {
            Style::new().fg(t.fg)
        };
        let lw = 19usize;
        let v = if sel {
            format!("◀ {} ▶", value)
        } else {
            value
        };
        rw(
            f,
            Paragraph::new(Line::from(vec![
                Span::raw(format!(" {:<lw$}", label, lw = lw)),
                Span::styled(
                    v,
                    if sel {
                        Style::new().fg(t.accent).add_modifier(BOLD)
                    } else {
                        Style::new().fg(t.dim)
                    },
                ),
            ]))
            .style(style),
            r,
        );
        app.hits.push((r, Hit::CtlTune(i)));
    }

    // --- rear button guide
    let b = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::new().fg(t.border))
        .title(Span::styled(
            " Rear buttons (SDL) ",
            Style::new().fg(t.accent).add_modifier(BOLD),
        ));
    let gi = b.inner(guide);
    rw(f, b, guide);
    let mut lines = vec![Line::from(Span::styled(
        format!(" {:<17}{:<7}{:<7}{:<7}{}", "", "P1", "P2", "P3", "P4"),
        Style::new().fg(t.dim),
    ))];
    for (pad, a, b2, c, d) in controls::REAR_GUIDE {
        lines.push(Line::from(format!(
            " {:<17}{:<7}{:<7}{:<7}{}",
            pad, a, b2, c, d
        )));
    }
    rw(f, Paragraph::new(lines), gi);
}

// ------------------------------------------------------------------ in-game controls tab

fn draw_ingame(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let ten = app.tenfoot();
    let sec_h = if ten { 3 } else { 1 };
    let [bar, _, secs, _, main] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(sec_h),
        Constraint::Length(1),
        Constraint::Min(3),
    ])
    .areas(area);

    // bar: profile / template / reset / toggles
    let mut x = bar.x;
    for (i, label) in app.ig_bar_labels().into_iter().enumerate() {
        let w = label.chars().count() as u16 + 4;
        if x + w > bar.right() {
            break;
        }
        let r = Rect::new(x, bar.y, w, 3);
        let focused = app.ig_focus == IgFocus::Bar(i) && app.modal.is_none();
        let off = (i == 3 && !app.settings.ingame_remap) || (i == 4 && !app.ig_profile.enabled);
        let style = if focused {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else if off {
            Style::new().bg(t.surface).fg(t.danger)
        } else {
            Style::new().bg(t.surface).fg(t.fg)
        };
        button_block(f, r, &label, style, focused, &t);
        app.hits.push((r, Hit::IgBar(i)));
        x += w + 1;
    }

    // section tabs
    let labels: Vec<String> = IG_SECTIONS.iter().map(|s| s.to_string()).collect();
    let section = app.ig_section;
    tabs(f, app, secs, &labels, section);
    let sec_focus = matches!(app.ig_focus, IgFocus::Sections(_));
    let n = labels.len();
    for h in app.hits.iter_mut().rev().take(n) {
        if let Hit::Tab(i) = h.1 {
            h.1 = Hit::IgSection(i);
        }
    }
    if sec_focus {
        rw(
            f,
            Paragraph::new(Span::styled("◀ ▶ section", Style::new().fg(t.accent))),
            Rect::new(secs.right().saturating_sub(12), secs.y, 12, 1),
        );
    }
    let custom_note = if app.ig_target.is_some() && !app.ig_is_custom() {
        " (editing creates a custom profile for this game)"
    } else {
        ""
    };
    if !custom_note.is_empty() && secs.width > 90 {
        let w = custom_note.chars().count() as u16;
        rw(
            f,
            Paragraph::new(Span::styled(custom_note, Style::new().fg(t.dim))),
            Rect::new(secs.right() - w, secs.y + sec_h - 1, w, 1),
        );
    }

    let wide = main.width >= 110;
    let (content, preview) = if wide {
        let [a, _, b] = Layout::horizontal([
            Constraint::Min(50),
            Constraint::Length(1),
            Constraint::Length(40),
        ])
        .areas(main);
        (a, Some(b))
    } else {
        (main, None)
    };

    // rows
    let rows = app.ig_rows();
    let rh: u16 = if ten { 2 } else { 1 };
    let table = app.ig_section == 0;
    let mut top = content.y;
    if table {
        let hdr = Style::new().fg(t.accent).add_modifier(BOLD);
        let cw = content.width.saturating_sub(20);
        let w0 = (cw * 2 / 5).max(12);
        let w1 = (cw * 2 / 5).max(12);
        rw(
            f,
            Paragraph::new(Span::styled("Physical", hdr)),
            Rect::new(content.x, top, 20, 1),
        );
        rw(
            f,
            Paragraph::new(Span::styled("Output", hdr)),
            Rect::new(content.x + 20, top, w0, 1),
        );
        rw(
            f,
            Paragraph::new(Span::styled("While shift held", hdr)),
            Rect::new(content.x + 20 + w0, top, w1, 1),
        );
        rw(
            f,
            Paragraph::new(Span::styled("Mode", hdr)),
            Rect::new(content.x + 20 + w0 + w1, top, cw - w0 - w1, 1),
        );
        top += 1;
    }
    let body = Rect::new(
        content.x,
        top,
        content.width,
        content.bottom().saturating_sub(top),
    );
    let vis = (body.height / rh).max(1) as usize;
    let (fr, fc) = match app.ig_focus {
        IgFocus::Row(r, c) => (r.min(rows.len().saturating_sub(1)), c),
        _ => (usize::MAX, 0),
    };
    let start = if fr != usize::MAX && fr >= vis {
        fr + 1 - vis
    } else {
        0
    };
    for (i, row) in rows.iter().enumerate().skip(start).take(vis) {
        let y = body.y + (i - start) as u16 * rh;
        let (label, value) = app.ig_row_text(*row);
        let row_focus = fr == i && app.modal.is_none();
        let is_bind = row.bind().is_some();
        let cell = |focused: bool, empty: bool| {
            if focused {
                Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
            } else if empty {
                Style::new().bg(t.surface).fg(t.dim)
            } else {
                Style::new().bg(t.surface).fg(t.fg)
            }
        };
        if table && *row != IgRow::ShiftButton {
            let IgRow::Button(b) = row else { continue };
            let cw = content.width.saturating_sub(20);
            let w0 = (cw * 2 / 5).max(12);
            let w1 = (cw * 2 / 5).max(12);
            let normal = crate::app::binding_of(&app.ig_profile, BindRef::Button(*b));
            let shift = crate::app::binding_of(&app.ig_profile, BindRef::Shift(*b));
            let shift_txt = if shift.is_empty() {
                "(same)".to_string()
            } else {
                shift.label()
            };
            let mode = normal.mode.label().to_string();
            let live = app.pad_state.buttons.contains(b);
            let lab_style = if live {
                Style::new().fg(Color::Black).bg(t.ok).add_modifier(BOLD)
            } else if row_focus {
                Style::new().fg(t.fg).add_modifier(BOLD)
            } else {
                Style::new().fg(t.fg)
            };
            rw(
                f,
                Paragraph::new(Span::styled(truncate(&label, 19), lab_style)),
                Rect::new(content.x, y, 19, 1),
            );
            for (c, (x, w, txt, empty)) in [
                (
                    content.x + 20,
                    w0,
                    normal
                        .outs
                        .iter()
                        .map(|o| o.label())
                        .collect::<Vec<_>>()
                        .join(" + "),
                    normal.is_empty(),
                ),
                (content.x + 20 + w0, w1, shift_txt, shift.is_empty()),
                (content.x + 20 + w0 + w1, cw - w0 - w1, mode, false),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::new(x, y, w.saturating_sub(1), rh);
                let txt = if txt.is_empty() {
                    "—".to_string()
                } else {
                    txt
                };
                rw(
                    f,
                    Paragraph::new(Span::raw(format!(
                        " {}",
                        truncate(&txt, w.saturating_sub(2) as usize)
                    )))
                    .style(cell(row_focus && fc.min(2) == c, empty)),
                    r,
                );
                app.hits.push((r, Hit::IgCell(i, c)));
            }
        } else {
            let lw = 24u16.min(content.width / 2);
            let r = Rect::new(content.x + lw, y, content.width.saturating_sub(lw + 1), rh);
            let lab = Style::new()
                .fg(if label.starts_with("  ") {
                    t.fg
                } else {
                    t.accent
                })
                .add_modifier(if label.starts_with("  ") {
                    Modifier::empty()
                } else {
                    BOLD
                });
            rw(
                f,
                Paragraph::new(Span::styled(label.clone(), lab)),
                Rect::new(content.x, y, lw, 1),
            );
            let shown = if row_focus && !is_bind {
                format!(" ◀ {} ▶", value)
            } else {
                format!(" {}", value)
            };
            rw(
                f,
                Paragraph::new(Span::raw(truncate(&shown, r.width as usize)))
                    .style(cell(row_focus, value == "—")),
                r,
            );
            app.hits.push((r, Hit::IgCell(i, 0)));
        }
    }
    if rows.len() > vis {
        let s = format!(" {}/{} ", fr.min(rows.len() - 1) + 1, rows.len());
        let w = s.chars().count() as u16;
        rw(
            f,
            Paragraph::new(Span::styled(s, Style::new().fg(t.dim))),
            Rect::new(content.right().saturating_sub(w), content.y, w, 1),
        );
    }

    if let Some(pv) = preview {
        draw_ingame_preview(f, app, pv);
    }
}

fn draw_ingame_preview(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let b = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::new().fg(t.border))
        .title(Span::styled(
            " Output preview ",
            Style::new().fg(t.accent).add_modifier(BOLD),
        ));
    let inner = b.inner(area);
    rw(f, b, area);
    let fr = app.ig_frame.clone();
    let st = &app.pad_state;
    let dim = Style::new().fg(t.dim);
    let on = Style::new().fg(t.ok).add_modifier(BOLD);
    let name = app
        .pad_status
        .name
        .clone()
        .unwrap_or_else(|| "No controller connected".into());
    let gyro = match (
        app.ig_profile.gyro.act,
        st.has_gyro,
        app.ig_preview.gyro_active(),
    ) {
        (crate::mapper::GyroAct::Off, _, _) => Span::styled("off", dim),
        (_, false, _) => Span::styled("no gyro on this controller", dim),
        (_, true, true) => Span::styled("ACTIVE", on),
        (_, true, false) => Span::styled("waiting for button", dim),
    };
    let list = |v: Vec<String>| {
        if v.is_empty() {
            "—".to_string()
        } else {
            v.join(" ")
        }
    };
    let stick = |s: (i16, i16)| {
        if s == (0, 0) {
            "centred".to_string()
        } else {
            format!("{:+.2}, {:+.2}", s.0 as f32 / 32767.0, s.1 as f32 / 32767.0)
        }
    };
    let mouse_rate = app.ig_mouse_rate;
    let moving = mouse_rate.0.abs() > 5.0 || mouse_rate.1.abs() > 5.0;
    let wheel = app
        .ig_wheel_at
        .filter(|(_, at)| at.elapsed().as_millis() < 500)
        .map(|(w, _)| if w > 0 { "↑" } else { "↓" });
    let pad_on = app.ig_profile.virtual_pad;
    let mut lines = vec![
        Line::from(Span::styled(
            truncate(&name, inner.width as usize),
            Style::new().fg(t.fg).add_modifier(BOLD),
        )),
        Line::from(vec![Span::styled("Gyro: ", dim), gyro]),
        Line::from(""),
        Line::from(Span::styled(
            if pad_on {
                "Virtual Xbox 360 pad"
            } else {
                "Virtual pad: off"
            },
            Style::new().fg(t.accent),
        )),
    ];
    if pad_on {
        lines.extend([
            Line::from(vec![
                Span::styled(" Buttons ", dim),
                Span::styled(
                    list(fr.pad.iter().map(|b| b.label().to_string()).collect()),
                    on,
                ),
            ]),
            Line::from(vec![
                Span::styled(" L stick ", dim),
                Span::raw(stick(fr.sticks[0])),
            ]),
            Line::from(vec![
                Span::styled(" R stick ", dim),
                Span::raw(stick(fr.sticks[1])),
            ]),
            Line::from(vec![
                Span::styled(" LT / RT ", dim),
                Span::raw(format!("{} / {}", fr.triggers[0], fr.triggers[1])),
            ]),
        ]);
    }
    lines.extend([
        Line::from(""),
        Line::from(Span::styled(
            "Virtual keyboard & mouse",
            Style::new().fg(t.accent),
        )),
        Line::from(vec![
            Span::styled(" Keys    ", dim),
            Span::styled(list(fr.keys.iter().cloned().collect()), on),
        ]),
        Line::from(vec![
            Span::styled(" Buttons ", dim),
            Span::styled(
                list(fr.mouse.iter().map(|m| m.label().to_string()).collect()),
                on,
            ),
        ]),
        Line::from(vec![
            Span::styled(" Motion  ", dim),
            if moving {
                Span::styled(
                    format!("{:+.0}, {:+.0} px/s", mouse_rate.0, mouse_rate.1),
                    on,
                )
            } else {
                Span::raw("still")
            },
        ]),
        Line::from(vec![
            Span::styled(" Wheel   ", dim),
            Span::styled(wheel.unwrap_or("—"), on),
        ]),
        Line::from(""),
    ]);
    let note = if !app.settings.ingame_remap {
        "Remapping is OFF for all games."
    } else if !app.ig_profile.enabled {
        "This profile is disabled: the game sees the real controller."
    } else {
        "Virtual devices are created only while a game runs. Press buttons to test the mapping."
    };
    lines.push(Line::from(Span::styled(note, dim)));
    rw(f, Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}

// ------------------------------------------------------------------ modals

pub fn modal_rect(app: &App, m: &Modal, area: Rect) -> Rect {
    let ten = app.tenfoot();
    match m {
        Modal::Options => {
            let rh = if ten { 2 } else { 1 };
            let n = app.option_rows().len() as u16;
            let w = (if ten { 82 } else { 70 }).min(area.width.saturating_sub(2));
            let h = (n * rh + 4).min(area.height.saturating_sub(header_height(app)));
            Rect::new(
                area.right().saturating_sub(w + 1),
                area.y + header_height(app),
                w,
                h,
            )
        }
        Modal::FilePicker(_)
        | Modal::ExePick { .. }
        | Modal::AppPick { .. }
        | Modal::RomScan { .. } => centered(
            area,
            (area.width * 4 / 5).max(40),
            (area.height * 4 / 5).max(10),
        ),
        Modal::Confirm { .. } => centered(area, 88, 9),
        Modal::Message { text, .. } => {
            let w = area.width.saturating_sub(4).min(100);
            let inner = w.saturating_sub(6).max(20) as usize;
            centered(
                area,
                w,
                (wrapped_lines(text, inner) as u16 + 7).min(area.height.saturating_sub(2)),
            )
        }
        Modal::TextEdit { .. } if app.osk.is_some() => centered(area, 72, 18),
        Modal::TextEdit { .. } => centered(area, 72, 8),
        Modal::OutPick { .. } => centered(area, 64, area.height.saturating_sub(4).min(34)),
        Modal::ProfilePick { entries, .. } => centered(
            area,
            60,
            (entries.len() as u16 * if ten { 2 } else { 1 } + 5).min(area.height.saturating_sub(4)),
        ),
        Modal::TemplatePick { .. } => centered(
            area,
            52,
            crate::mapper::TEMPLATES.len() as u16 * if ten { 2 } else { 1 } + 6,
        ),
        Modal::PresetPick { entries, .. } => {
            centered(area, 56, entries.len() as u16 * if ten { 2 } else { 1 } + 5)
        }
        Modal::ModInstall { staged, .. } => centered(
            area,
            88,
            (15 + u16::from(staged.wrapper.is_some()) * 3 + u16::from(staged.fomod) * 4)
                .min(area.height.saturating_sub(2)),
        ),
        Modal::Runtimes { .. } => centered(
            area,
            72,
            ((gamecfg::RUNTIMES.len() as u16 + 1) * if ten { 2 } else { 1 } + 7)
                .min(area.height.saturating_sub(4)),
        ),
        Modal::Categories { .. } => centered(
            area,
            60,
            ((app.library.categories.len() as u16 + 1) * if ten { 2 } else { 1 } + 7)
                .min(area.height.saturating_sub(4)),
        ),
    }
}

fn modal_buttons(f: &mut Frame, app: &mut App, area: Rect, labels: &[&str], sel: Option<usize>) {
    let t = app.theme;
    let mut x = area.x;
    for (i, l) in labels.iter().enumerate() {
        let w = l.chars().count() as u16 + 6;
        if x + w > area.right() {
            break;
        }
        let r = Rect::new(x, area.y, w, 3.min(area.height));
        let focused = sel == Some(i);
        let style = if focused {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else {
            Style::new().bg(t.surface).fg(t.fg)
        };
        button_block(f, r, l, style, focused, &t);
        app.hits.push((r, Hit::ModalButton(i)));
        x += w + 2;
    }
}

fn opt_value(app: &App, row: OptRow) -> (String, String) {
    let on = |b: bool| {
        if b {
            "[✓] On".to_string()
        } else {
            "[ ] Off".to_string()
        }
    };
    match row {
        OptRow::UiMode => (
            "Default UI".into(),
            app.settings.default_ui_mode.label().into(),
        ),
        OptRow::Sort => (
            "Sort games by".into(),
            format!("{} (←→)", app.settings.sort.label()),
        ),
        OptRow::Display => (
            "Library display".into(),
            app.settings.display_style.label().into(),
        ),
        OptRow::Sidebar => (
            "Side menu (desktop)".into(),
            format!(
                "{} · F3",
                if app.settings.sidebar {
                    "Shown"
                } else {
                    "Hidden"
                }
            ),
        ),
        OptRow::Categories => (
            "Categories…".into(),
            match app.library.categories.len() {
                0 => "none yet · create / rename / reorder".into(),
                n => format!("{} · rename / delete / reorder", n),
            },
        ),
        OptRow::Theme => ("Color theme".into(), app.theme.name.into()),
        OptRow::Images => (
            "Images".into(),
            format!("{} → {}", app.image_mode().label(), app.images.describe()),
        ),
        OptRow::ProtonDl => ("Proton downloads".into(), on(app.settings.proton_downloads)),
        OptRow::Sgdb => ("SteamGridDB covers".into(), on(app.settings.steamgriddb)),
        OptRow::SgdbKey => (
            "  └ API key".into(),
            if app.settings.steamgriddb_key.is_empty() {
                "not set (Enter)".into()
            } else {
                let k = &app.settings.steamgriddb_key;
                format!("••••{}", &k[k.len().saturating_sub(4)..])
            },
        ),
        OptRow::SgdbAuto => (
            "  └ Covers for new games".into(),
            if app.settings.auto_covers {
                "Automatic".into()
            } else {
                "Off".into()
            },
        ),
        OptRow::Updates => (
            "Check for updates".into(),
            match (&app.settings.update_check, &app.update) {
                (false, _) => "Off · asks GitHub once a day when on".into(),
                (true, Some(r)) => format!("On · {} available", r.version),
                (true, None) => "On · daily".into(),
            },
        ),
        OptRow::SgdbFetch => ("  └ Fetch missing covers".into(), "Enter".into()),
        OptRow::Controller => (
            format!("Controller ({})", crate::controller::backend_name()),
            format!(
                "{}{}",
                on(app.settings.controller),
                app.controller_info
                    .as_ref()
                    .map(|s| format!(" · {}", s))
                    .unwrap_or_default()
            ),
        ),
        OptRow::Controls => (
            "Controls (menu & in-game)…".into(),
            format!(
                "{}{}",
                app.controls.preset,
                if app.controls.modified {
                    " (modified)"
                } else {
                    ""
                }
            ),
        ),
        OptRow::IngameMenu => (
            "In-game menu (Guide button)".into(),
            format!(
                "{}{}",
                on(app.settings.ingame_menu),
                if app.settings.ingame_menu {
                    " · games running through Gamescope"
                } else {
                    ""
                }
            ),
        ),
        OptRow::TenfootGamescope => (
            "Gamescope (10-foot UI)".into(),
            format!(
                "{}{}",
                on(app.settings.tenfoot_gamescope),
                if crate::runners::which("gamescope").is_none() {
                    " · not installed"
                } else {
                    ""
                }
            ),
        ),
        OptRow::Themes => (
            "Edit themes…".into(),
            "make your own, check readability".into(),
        ),
        OptRow::Runners => (
            "Installed Wine/Proton…".into(),
            format!("{} found · view / remove", app.runners.len()),
        ),
        OptRow::DefaultRunner => (
            "Default runner".into(),
            app.settings
                .default_runner
                .as_ref()
                .map(|p| app.runner_name(p))
                .unwrap_or_else(|| "first found".into()),
        ),
        OptRow::Rescan => (
            "Rescan Wine/Proton".into(),
            format!("{} found", app.runners.len()),
        ),
        OptRow::Close => ("Close".into(), String::new()),
    }
}

fn draw_modal(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(m) = app.modal.clone() else { return };
    let t = app.theme;
    let ten = app.tenfoot();
    let rect = modal_rect(app, &m, area);
    rw(f, Clear, rect);
    match m {
        Modal::Options => {
            let block = Block::bordered()
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(options_red()))
                .title(Span::styled(
                    " ⚙ Options ",
                    Style::new()
                        .bg(options_red())
                        .fg(Color::White)
                        .add_modifier(BOLD),
                ))
                .title_alignment(Alignment::Right)
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            rw(f, block, rect);
            let rh = if ten { 2 } else { 1 };
            let rows = app.option_rows();
            let lw = 28u16.min(inner.width / 2);
            for (i, row) in rows.iter().enumerate() {
                let y = inner.y + i as u16 * rh;
                if y >= inner.bottom() {
                    break;
                }
                let r = Rect::new(inner.x, y, inner.width, 1);
                let sel = app.options_sel == i;
                let st = if sel {
                    Style::new().bg(t.select_bg).fg(t.fg).add_modifier(BOLD)
                } else {
                    Style::new().fg(t.fg)
                };
                let (label, value) = opt_value(app, *row);
                let vw = inner.width.saturating_sub(lw + 2) as usize;
                let mut spans = vec![
                    Span::styled(if sel { "▶ " } else { "  " }, Style::new().fg(t.accent)),
                    Span::raw(format!("{:<w$}", label, w = lw as usize)),
                ];
                if *row == OptRow::Theme {
                    spans.push(Span::styled("██ ", Style::new().fg(t.accent)));
                }
                let val_style = if sel {
                    Style::new().fg(t.accent).add_modifier(BOLD)
                } else {
                    Style::new().fg(t.dim)
                };
                spans.push(Span::styled(
                    truncate(&value, vw.saturating_sub(3)),
                    val_style,
                ));
                rw(f, Paragraph::new(Line::from(spans)).style(st), r);
                app.hits
                    .push((Rect::new(inner.x, y, inner.width, rh), Hit::OptionRow(i)));
            }
            let note_y = inner.bottom().saturating_sub(0);
            if note_y < rect.bottom().saturating_sub(1) {
                rw(
                    f,
                    Paragraph::new(Span::styled(
                        format!(
                            "F2 / controller Back switches {} UI now",
                            app.ui_mode.toggle().label()
                        ),
                        Style::new().fg(t.dim),
                    )),
                    Rect::new(inner.x, note_y, inner.width, 1),
                );
            }
        }
        Modal::Message { title, text, error } => {
            let col = if error { t.danger } else { t.accent };
            let block = Block::bordered()
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(col))
                .title(Span::styled(
                    format!(" {} ", title),
                    Style::new().fg(col).add_modifier(BOLD),
                ))
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 2,
                vertical: 1,
            });
            rw(f, block, rect);
            let [txt, btn] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).areas(inner);
            let total = wrapped_lines(&text, txt.width as usize) as u16;
            let max_scroll = total.saturating_sub(txt.height);
            app.message_scroll = app.message_scroll.min(max_scroll);
            rw(
                f,
                Paragraph::new(text)
                    .wrap(Wrap { trim: false })
                    .scroll((app.message_scroll, 0)),
                txt,
            );
            modal_buttons(f, app, btn, &["OK"], Some(0));
            if max_scroll > 0 {
                let hint = format!("↑↓ scroll · {}/{}", app.message_scroll, max_scroll);
                let w = hint.chars().count() as u16;
                rw(
                    f,
                    Paragraph::new(Span::styled(hint, Style::new().fg(t.dim))),
                    Rect::new(btn.right().saturating_sub(w), btn.y + 1, w, 1),
                );
            }
        }
        Modal::Confirm { kind, sel } => {
            let (title, text) = match &kind {
                ConfirmKind::Uninstall { id, can_delete_prefix } => {
                    let name = app.library.get(id).map(|g| g.name.clone()).unwrap_or_default();
                    (
                        " Uninstall ".to_string(),
                        if *can_delete_prefix {
                            format!("Remove \"{}\"? You can also delete its Wine prefix (installed files & saves).", name)
                        } else {
                            format!("Remove \"{}\" from the library? Files on disk are left untouched.", name)
                        },
                    )
                }
                ConfirmKind::RemoveRunner(a) => (" Delete runner ".to_string(), format!("Delete {} from disk?", a)),
                ConfirmKind::DeletePreset(n) => (" Delete preset ".to_string(), format!("Delete the control preset \"{}\"?", n)),
                ConfirmKind::DeleteCategory { name, .. } => (
                    " Delete category ".to_string(),
                    format!("Delete the category \"{}\"? Its games stay in your library.", name),
                ),
                ConfirmKind::PageEntry(row) => {
                    let g = app.detail_game();
                    let what = match row {
                        gamecfg::PageRow::Env(i) => g
                            .and_then(|g| g.env.get(*i))
                            .map(|e| format!("the variable {}", e.key)),
                        gamecfg::PageRow::Dll(i) => g
                            .and_then(|g| g.dll_overrides.get(*i))
                            .map(|o| format!("the override for {}.dll", o.name)),
                        gamecfg::PageRow::Launch(i) => g
                            .and_then(|g| g.launch_options.get(*i))
                            .map(|o| format!("the launch option \"{}\"", o.name)),
                        gamecfg::PageRow::SaveLoc(i) => app
                            .save_info
                            .get(&app.detail_id)
                            .and_then(|s| s.locs.get(*i))
                            .map(|(l, _)| format!("the save location {}", l.path.display())),
                        gamecfg::PageRow::Backup(i) => app
                            .save_info
                            .get(&app.detail_id)
                            .and_then(|s| s.backups.get(*i))
                            .map(|b| format!("the backup from {} ({})", library::format_local(b.time), b.kind_label())),
                        gamecfg::PageRow::Mod(i) => app
                            .page_mods
                            .mods
                            .get(*i)
                            .map(|m| format!("the mod \"{}\" (later mods win when files clash)", m.name)),
                        _ => None,
                    };
                    (
                        " Change entry ".to_string(),
                        format!("What should happen to {}?", what.unwrap_or_else(|| "this entry".into())),
                    )
                }
                ConfirmKind::DownloadForeign(a) => (
                    " Different CPU ".to_string(),
                    format!(
                        "{} is built for {}, but this PC is {}. It won't run here — download it only if you'll copy it to such a machine.",
                        a.tag,
                        a.arch().long_label(),
                        crate::runners::Arch::host().long_label()
                    ),
                ),
                ConfirmKind::RestoreSave { game_id, when, .. } => (
                    " Restore saves ".to_string(),
                    format!(
                        "Put back {}'s saves from {}? The saves there now are backed up first, so you can undo this.",
                        app.library.get(game_id).map(|g| g.name.clone()).unwrap_or_default(),
                        when
                    ),
                ),
                ConfirmKind::DeleteTheme(name) => (
                    " Delete theme ".to_string(),
                    format!("Delete the theme {} and its file? This can't be undone.", name),
                ),
                ConfirmKind::DeleteBackup { when, .. } => (
                    " Delete backup ".to_string(),
                    format!("Delete the save backup from {}? This can't be undone.", when),
                ),
                ConfirmKind::RemoveMod { name, .. } => (
                    " Remove mod ".to_string(),
                    format!(
                        "Uninstall \"{}\"? Its files leave the game folder and the game's own files it replaced come back.",
                        name
                    ),
                ),
                ConfirmKind::DeleteRunner { name, root, games } => (
                    " Remove Wine/Proton ".to_string(),
                    if games.is_empty() {
                        format!("Delete {} from disk?\n{}", name, root.display())
                    } else {
                        format!(
                            "Delete {}? {} game(s) use it: {}. They won't start until you pick another runner (press E on the game).",
                            name,
                            games.len(),
                            games.join(", ")
                        )
                    },
                ),
            };
            let block = Block::bordered()
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(t.danger))
                .title(Span::styled(
                    title,
                    Style::new().fg(t.danger).add_modifier(BOLD),
                ))
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 2,
                vertical: 1,
            });
            rw(f, block, rect);
            let [txt, btn] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).areas(inner);
            rw(f, Paragraph::new(text).wrap(Wrap { trim: true }), txt);
            let labels = Modal::confirm_buttons(&kind);
            modal_buttons(f, app, btn, &labels, Some(sel));
        }
        Modal::TextEdit {
            title,
            value,
            secret,
            ..
        } => {
            let block = Block::bordered()
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(t.accent))
                .title(Span::styled(
                    format!(" {} ", title),
                    Style::new().fg(t.accent).add_modifier(BOLD),
                ))
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 2,
                vertical: 1,
            });
            rw(f, block, rect);
            let osk_h = if app.osk.is_some() { 10 } else { 0 };
            let [input, _, keys, btn] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(osk_h),
                Constraint::Length(3),
            ])
            .areas(inner);
            if let Some(o) = app.osk {
                draw_osk(f, &t, keys, o);
            }
            let shown = if secret && !value.is_empty() {
                format!(
                    "{}{}",
                    "•".repeat(value.chars().count().saturating_sub(4)),
                    value
                        .chars()
                        .rev()
                        .take(4)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect::<String>()
                )
            } else {
                value.clone()
            };
            rw(
                f,
                Paragraph::new(Line::from(vec![
                    Span::raw(truncate_left(
                        &shown,
                        inner.width.saturating_sub(2) as usize,
                    )),
                    Span::styled("▏", Style::new().fg(t.accent)),
                ]))
                .style(Style::new().bg(t.select_bg)),
                input,
            );
            modal_buttons(f, app, btn, &["OK", "Cancel"], None);
        }
        Modal::OutPick {
            target,
            filter,
            sel,
            checked,
        } => {
            let block =
                panel(&t, " Choose output ".into()).style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 0,
            });
            rw(f, block, rect);
            let [head, list, foot] = Layout::vertical([
                Constraint::Length(3),
                Constraint::Min(3),
                Constraint::Length(2),
            ])
            .areas(inner);
            let current = crate::app::binding_of(&app.ig_profile, target).label();
            rw(
                f,
                Paragraph::new(vec![
                    Line::from(vec![
                        Span::styled("Current: ", Style::new().fg(t.dim)),
                        Span::raw(current),
                    ]),
                    Line::from(vec![
                        Span::styled("Filter: ", Style::new().fg(t.dim)),
                        Span::styled(
                            format!("{}▏", filter),
                            Style::new().fg(t.accent).add_modifier(BOLD),
                        ),
                    ]),
                    Line::from(Span::styled(
                        if checked.is_empty() {
                            "Type to filter · Enter picks · Tab / (X) adds to a combo".to_string()
                        } else {
                            format!(
                                "Combo: {}  (Enter to apply)",
                                checked
                                    .iter()
                                    .map(|o| o.label())
                                    .collect::<Vec<_>>()
                                    .join(" + ")
                            )
                        },
                        Style::new().fg(if checked.is_empty() { t.dim } else { t.ok }),
                    )),
                ]),
                head,
            );
            let items: Vec<Line<'static>> = crate::app::out_items(&filter)
                .into_iter()
                .map(|(o, label)| {
                    let mark = match &o {
                        Some(o) if checked.contains(o) => "[x] ",
                        Some(_) => "[ ] ",
                        None => "    ",
                    };
                    let cat = match &o {
                        Some(crate::mapper::Out::Key(_)) => Style::new().fg(t.fg),
                        Some(crate::mapper::Out::Mouse(_))
                        | Some(crate::mapper::Out::WheelUp)
                        | Some(crate::mapper::Out::WheelDown) => Style::new().fg(t.ok),
                        Some(_) => Style::new().fg(t.accent),
                        None => Style::new().fg(t.dim),
                    };
                    Line::from(vec![
                        Span::styled(mark, Style::new().fg(t.dim)),
                        Span::styled(label, cat),
                    ])
                })
                .collect();
            draw_list(f, app, list, &items, sel, true);
            rw(
                f,
                Paragraph::new(Span::styled(
                    "accent = gamepad · green = mouse · white = keyboard",
                    Style::new().fg(t.dim),
                )),
                Rect::new(foot.x, foot.y + 1, foot.width, 1),
            );
        }
        Modal::ProfilePick { entries, sel } => {
            let block = panel(&t, " Edit in-game profile for… ".into())
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            rw(f, block, rect);
            let items: Vec<Line<'static>> = entries
                .iter()
                .map(|(target, name, custom)| {
                    let note = match (target, custom) {
                        (None, _) => "  used by games without their own profile",
                        (Some(_), true) => "  custom profile",
                        (Some(_), false) => "  uses global default",
                    };
                    Line::from(vec![
                        Span::raw(name.clone()),
                        Span::styled(note, Style::new().fg(t.dim)),
                    ])
                })
                .collect();
            draw_list(f, app, inner, &items, sel, true);
        }
        Modal::TemplatePick { sel } => {
            let block = panel(&t, " Start from a template ".into())
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            rw(f, block, rect);
            let notes = [
                "Xbox pad passthrough, right pad = mouse",
                "Gamepad + gyro → right stick while LT held",
                "WASD, mouse look, gyro aim on LT",
                "Gamepad with sticks swapped",
            ];
            let items: Vec<Line<'static>> = crate::mapper::TEMPLATES
                .iter()
                .zip(notes)
                .map(|(n, d)| {
                    Line::from(vec![
                        Span::raw(n.to_string()),
                        Span::styled(format!("  {}", d), Style::new().fg(t.dim)),
                    ])
                })
                .collect();
            let [list, warn] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
            draw_list(f, app, list, &items, sel, true);
            rw(
                f,
                Paragraph::new(Span::styled(
                    "Replaces this profile's current mapping.",
                    Style::new().fg(t.danger),
                )),
                warn,
            );
        }
        Modal::Categories { pick, sel } => {
            let title = if pick.is_some() {
                " Categories for this game "
            } else {
                " Categories "
            };
            let block = panel(&t, title.into()).style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            f.render_widget(block, rect);
            let [list_area, _, help] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Length(2),
            ])
            .areas(inner);
            let mut items: Vec<Line<'static>> = app
                .library
                .categories
                .iter()
                .map(|c| {
                    let n = app.library.in_category(c).len();
                    let mut spans = Vec::new();
                    if let Some(p) = &pick {
                        let on = p.iter().any(|x| x.eq_ignore_ascii_case(c));
                        spans.push(Span::styled(
                            if on { "[x] " } else { "[ ] " },
                            Style::new().fg(if on { t.accent } else { t.dim }),
                        ));
                    }
                    spans.push(Span::raw(c.clone()));
                    spans.push(Span::styled(
                        format!("  {} game{}", n, if n == 1 { "" } else { "s" }),
                        Style::new().fg(t.dim),
                    ));
                    Line::from(spans)
                })
                .collect();
            items.push(Line::from(Span::styled(
                "+ New category…",
                Style::new().fg(t.accent).add_modifier(BOLD),
            )));
            draw_list(f, app, list_area, &items, sel, true);
            let ten = app.tenfoot();
            let hint = match (pick.is_some(), ten) {
                (true, false) => "Enter/Space tick · E rename · X delete · [ ] move · Esc done",
                (false, false) => "Enter/E rename · X delete · [ ] move up/down · Esc back",
                (true, true) => "(A) tick · (Y) rename · (LB)/(RB) move · (B) done",
                (false, true) => "(A)/(Y) rename · (LB)/(RB) move · (B) back",
            };
            rw(
                f,
                Paragraph::new(Span::styled(hint, Style::new().fg(t.dim)))
                    .wrap(Wrap { trim: true }),
                help,
            );
        }
        Modal::ModInstall {
            game_id,
            staged,
            strip,
            sel,
        } => {
            let block =
                panel(&t, " Install mod ".into()).style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 2,
                vertical: 1,
            });
            rw(f, block, rect);
            let [txt, btn] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).areas(inner);
            let dim = Style::new().fg(t.dim);
            let label = |s: &str| Span::styled(format!("{:<10}", s), dim);
            let w = (txt.width as usize).saturating_sub(11);
            let root = app
                .library
                .get(&game_id)
                .and_then(|g| app.mod_root(g))
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            let skip = staged.wrapper.is_some() && strip;
            let shown = if skip { &staged.inside } else { &staged.top };
            let mut contents = shown.iter().take(8).cloned().collect::<Vec<_>>().join("  ");
            if shown.len() > 8 {
                contents += &format!("  +{} more", shown.len() - 8);
            }
            let mut lines = vec![
                Line::from(Span::styled(
                    staged.name.clone(),
                    Style::new().fg(t.accent).add_modifier(BOLD),
                )),
                Line::from(vec![
                    label("From"),
                    Span::raw(truncate_left(&staged.source, w)),
                ]),
                Line::from(vec![label("Files"), Span::raw(format!("{}", staged.files))]),
                Line::from(vec![label("Into"), Span::raw(truncate_left(&root, w))]),
                Line::from(vec![label("Adds"), Span::raw(truncate_left(&contents, w))]),
            ];
            if let Some(wr) = &staged.wrapper {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    if strip {
                        format!("Everything is inside one folder, \"{}\"; its contents go straight into the game folder.", wr)
                    } else {
                        format!("The folder \"{}\" itself is copied into the game folder.", wr)
                    },
                    dim,
                )));
            }
            if staged.fomod {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "This mod has an installer with options (FOMOD), which play_killer can't run: everything is copied as is. Check the mod's page for which folders to use, or install it from a folder you've picked them into.",
                    Style::new().fg(t.bright),
                )));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Files it replaces are backed up and come back when you switch it off or remove it.",
                dim,
            )));
            rw(f, Paragraph::new(lines).wrap(Wrap { trim: true }), txt);
            let labels = App::mod_install_buttons(&staged, strip);
            modal_buttons(f, app, btn, &labels, Some(sel));
        }
        Modal::Runtimes { checked, sel, .. } => {
            let block =
                panel(&t, " Install runtimes ".into()).style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            f.render_widget(block, rect);
            let [list_area, _, help] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Length(2),
            ])
            .areas(inner);
            let mut items: Vec<Line<'static>> = gamecfg::RUNTIMES
                .iter()
                .zip(checked.iter())
                .map(|((verb, what), on)| {
                    Line::from(vec![
                        Span::styled(
                            if *on { "[x] " } else { "[ ] " },
                            Style::new().fg(if *on { t.accent } else { t.dim }),
                        ),
                        Span::raw(what.to_string()),
                        Span::styled(format!("  {}", verb), Style::new().fg(t.dim)),
                    ])
                })
                .collect();
            let n = checked.iter().filter(|c| **c).count();
            items.push(Line::from(Span::styled(
                if n == 0 {
                    "Install (tick some first)".to_string()
                } else {
                    format!("Install {} with winetricks", n)
                },
                Style::new().fg(t.accent).add_modifier(BOLD),
            )));
            draw_list(f, app, list_area, &items, sel, true);
            rw(
                f,
                Paragraph::new(Span::styled(
                    "Only install what a game or mod asks for. Runs in the background; the game page shows it as running.",
                    Style::new().fg(t.dim),
                ))
                .wrap(Wrap { trim: true }),
                help,
            );
        }
        Modal::PresetPick { entries, sel } => {
            let block =
                panel(&t, " Control presets ".into()).style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            f.render_widget(block, rect);
            let items: Vec<Line<'static>> = entries
                .iter()
                .map(|e| {
                    let current = e.name == app.controls.preset;
                    Line::from(vec![
                        Span::raw(e.name.clone()),
                        Span::styled(
                            if e.builtin { "  built-in" } else { "  custom" },
                            Style::new().fg(t.dim),
                        ),
                        Span::styled(
                            if current { "  ● current" } else { "" },
                            Style::new().fg(t.ok),
                        ),
                    ])
                })
                .collect();
            draw_list(f, app, inner, &items, sel, true);
        }
        Modal::RomScan {
            emulator,
            games,
            picked,
            category,
            sel,
        } => {
            let block = panel(&t, format!(" Add {} games ", emulator.name))
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            rw(f, block, rect);
            let [list, _, help] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Length(2),
            ])
            .areas(inner);
            let dim = Style::new().fg(t.dim);
            let tick = |on: bool| {
                Span::styled(
                    if on { "[x] " } else { "[ ] " },
                    Style::new().fg(if on { t.accent } else { t.dim }),
                )
            };
            let n = picked.iter().filter(|p| **p).count();
            let mut items: Vec<Line<'static>> = vec![
                Line::from(Span::styled(
                    format!(
                        "+ Add {} game{} to the library",
                        n,
                        if n == 1 { "" } else { "s" }
                    ),
                    Style::new().fg(t.accent).add_modifier(BOLD),
                )),
                Line::from(vec![
                    tick(category),
                    Span::raw(format!(
                        "File them under the category {}",
                        emulator.category
                    )),
                ]),
            ];
            let w = (list.width as usize).saturating_sub(4);
            for (g, on) in games.iter().zip(&picked) {
                let file = g
                    .path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut v = vec![
                    tick(*on),
                    Span::styled(g.name.clone(), Style::new().fg(t.white)),
                ];
                if g.discs > 1 {
                    v.push(Span::styled(
                        format!("  {} discs", g.discs),
                        Style::new().fg(t.accent),
                    ));
                }
                let used: usize = v.iter().map(|s| s.width()).sum();
                v.push(Span::styled(
                    format!("  {}", truncate(&file, w.saturating_sub(used + 2))),
                    dim,
                ));
                items.push(Line::from(v));
            }
            draw_list(f, app, list, &items, sel, true);
            rw(
                f,
                Paragraph::new(Span::styled(
                    "One entry per game, started with this emulator. Multi-disc games start at disc 1 (change discs from the emulator's menu, or use an .m3u playlist). Each entry's saves page shows the emulator's memory cards, shared by all its games.",
                    dim,
                ))
                .wrap(Wrap { trim: true }),
                help,
            );
        }
        Modal::AppPick { found, sel } => {
            let block = panel(&t, " Pick an installed emulator or app ".into())
                .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            rw(f, block, rect);
            let [list, _, help] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Length(2),
            ])
            .areas(inner);
            let dim = Style::new().fg(t.dim);
            let mut items: Vec<Line<'static>> = found
                .iter()
                .map(|fd| {
                    let emu = fd.emulator.and_then(crate::native::emulator);
                    let mut v = vec![
                        Span::styled(
                            if emu.is_some() { "◆ " } else { "  " },
                            Style::new().fg(t.accent),
                        ),
                        Span::styled(fd.name.clone(), Style::new().fg(t.white)),
                        Span::styled(format!("  {}", fd.how), Style::new().fg(t.accent)),
                    ];
                    if let Some(e) = emu {
                        v.push(Span::styled(format!(" · {}", e.systems), dim));
                    }
                    let what = if fd.args.is_empty() {
                        fd.exe.display().to_string()
                    } else {
                        fd.args.trim_start_matches("run ").to_string()
                    };
                    v.push(Span::styled(format!("  {}", what), dim));
                    Line::from(v)
                })
                .collect();
            items.push(Line::from(Span::styled(
                "Browse for a program or AppImage…",
                Style::new().fg(t.accent),
            )));
            draw_list(f, app, list, &items, sel, true);
            rw(
                f,
                Paragraph::new(Span::styled(
                    if found.is_empty() {
                        "No Flatpak apps, AppImages or known emulators were found. Browse for the program instead."
                    } else {
                        "◆ known emulators. Flatpak apps, emulators in your PATH and AppImages in ~/Applications, ~/AppImages, ~/Apps, ~/bin, ~/.local/bin and ~/Downloads are listed."
                    },
                    dim,
                ))
                .wrap(Wrap { trim: true }),
                help,
            );
        }
        Modal::ExePick {
            draft,
            candidates,
            sel,
        } => {
            let block = panel(
                &t,
                format!(
                    " {} installed — which program should Play launch? ",
                    draft.name
                ),
            )
            .style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 1,
            });
            rw(f, block, rect);
            let root = crate::runners::drive_c(draft.runner_kind, &draft.prefix);
            let mut items: Vec<Line<'static>> = candidates
                .iter()
                .map(|p| {
                    let rel = p.strip_prefix(&root).unwrap_or(p).display().to_string();
                    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    Line::from(vec![
                        Span::raw(format!("C:/{}", rel)),
                        Span::styled(
                            format!("  {}", downloads::human_size(size)),
                            Style::new().fg(t.dim),
                        ),
                    ])
                })
                .collect();
            items.push(Line::from(Span::styled(
                "Browse for another file…",
                Style::new().fg(t.accent),
            )));
            draw_list(f, app, inner, &items, sel, true);
        }
        Modal::FilePicker(fp) => {
            let what = match fp.target {
                PickTarget::FormPath => "Choose an executable or installer",
                PickTarget::FormIcon => "Choose an icon image",
                PickTarget::FormRom => "Choose the game file (disc image or ROM)",
                PickTarget::RomFolder => {
                    "Choose the folder with your games (press . to use the current folder)"
                }
                PickTarget::FormPrefix => {
                    "Choose a prefix folder (press . to use the current folder)"
                }
                PickTarget::InstalledExe(_) => "Choose the installed game's executable",
                PickTarget::Game(gamecfg::GamePick::RunExe(_)) => {
                    "Choose a program to run in the game's prefix"
                }
                PickTarget::Game(gamecfg::GamePick::LaunchOption(_)) => {
                    "Choose the program for the new launch option"
                }
                PickTarget::Game(gamecfg::GamePick::ModArchive(_)) => "Choose a mod archive",
                PickTarget::Game(gamecfg::GamePick::ModFolder(_)) => {
                    "Choose the mod's folder (press . to use the current folder)"
                }
                PickTarget::Game(gamecfg::GamePick::ModRoot(_)) => {
                    "Choose where mods go (press . to use the current folder)"
                }
                PickTarget::Game(gamecfg::GamePick::SaveLoc(_)) => {
                    "Choose the save folder (press . to use the current folder)"
                }
                PickTarget::Game(gamecfg::GamePick::SavesDir) => {
                    "Choose where backups go (press . to use the current folder)"
                }
            };
            let block = panel(&t, format!(" {} ", what)).style(Style::new().bg(t.surface).fg(t.fg));
            let inner = block.inner(rect).inner(Margin {
                horizontal: 1,
                vertical: 0,
            });
            rw(f, block, rect);
            let [path_line, list] =
                Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(inner);
            rw(
                f,
                Paragraph::new(Span::styled(
                    truncate_left(&fp.dir.display().to_string(), path_line.width as usize),
                    Style::new().fg(t.accent).add_modifier(BOLD),
                )),
                path_line,
            );
            let items: Vec<Line<'static>> = fp
                .entries
                .iter()
                .map(|(name, _, is_dir)| {
                    if *is_dir {
                        Line::from(Span::styled(name.clone(), Style::new().fg(t.accent)))
                    } else {
                        Line::from(Span::raw(name.clone()))
                    }
                })
                .collect();
            if items.is_empty() {
                rw(
                    f,
                    Paragraph::new(Span::styled("(empty)", Style::new().fg(t.dim))),
                    list,
                );
            }
            draw_list(f, app, list, &items, fp.sel, true);
        }
    }
}

/// Render clipped to the frame, so tiny terminals never panic.
fn rw<W: ratatui::widgets::Widget>(f: &mut Frame, w: W, r: Rect) {
    let r = r.intersection(f.area());
    if r.width > 0 && r.height > 0 {
        f.render_widget(w, r);
    }
}

/// Lines `text` occupies when word-wrapped to `width` columns (conservative estimate).
fn wrapped_lines(text: &str, width: usize) -> usize {
    let width = width.max(10);
    text.lines()
        .map(|line| {
            let mut rows = 1;
            let mut col = 0;
            for word in line.split(' ') {
                let w = word.chars().count();
                if col > 0 && col + 1 + w > width {
                    rows += 1;
                    col = 0;
                }
                col += if col > 0 { 1 } else { 0 } + w;
                while col > width {
                    rows += 1;
                    col -= width;
                }
            }
            rows
        })
        .sum()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The screen as plain text.
    pub(crate) fn screen_text(app: &mut App, w: u16, h: u16) -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
                    + "\n"
            })
            .collect()
    }

    #[test]
    fn controls_screen_shows_both_trackpads() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let root = std::env::temp_dir().join(format!("pk-ui-{}", std::process::id()));
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::new(crate::config::Paths::at(&root).unwrap(), tx);
        app.images = crate::images::Images::new(crate::config::ImageMode::Ascii, root.clone());
        app.controls = crate::controls::Controls::default();
        app.open_controls();
        app.pad_status = crate::controller::PadStatus {
            backend: "SDL3",
            name: Some("Steam Controller".into()),
            count: 1,
            touchpads: 2,
            has_paddles: true,
            fingers: vec![(0, 0.2, 0.5), (1, 0.8, 0.5)],
            held: vec![crate::controls::PadInput::Paddle1],
            ids: vec![(0x28de, 0x1302)],
            has_gyro: true,
        };
        app.last_pad = Some((
            crate::controls::PadInput::Touch2SwipeDown,
            std::time::Instant::now(),
        ));
        let mut term = Terminal::new(TestBackend::new(160, 48)).unwrap();
        term.draw(|f| draw(f, &mut app)).unwrap();
        let buf = term.backend().buffer().clone();
        let text: String = (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        for needle in [
            "left pad",
            "right pad",
            "SDL3 · 2 trackpads · rear paddles",
            "Held: Rear R4 (P1)",
            "R-pad Down → Page down",
            "Steam Ctrl '26",
        ] {
            assert!(text.contains(needle), "missing {:?}\n{}", needle, text);
        }
        assert_eq!(text.matches('●').count(), 2, "one finger dot per trackpad");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The screen as HTML (one coloured span per run of equal cells), for README screenshots.
    pub(crate) fn screen_html(app: &mut App, w: u16, h: u16) -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let buf = term.backend().buffer().clone();
        let css = |c: Color, dflt: &str| match c {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            Color::Indexed(i) if i >= 16 => {
                let (r, g, b) = crate::theme::xterm(i);
                format!("#{r:02x}{g:02x}{b:02x}")
            }
            // a typical terminal palette (VS Code's), for the terminal theme
            Color::Black | Color::Indexed(0) => "#000000".into(),
            Color::Red | Color::Indexed(1) => "#cd3131".into(),
            Color::Green | Color::Indexed(2) => "#0dbc79".into(),
            Color::Yellow => "#e5e510".into(),
            Color::Blue => "#2472c8".into(),
            Color::Magenta => "#bc3fbc".into(),
            Color::Cyan => "#11a8cd".into(),
            Color::Gray => "#e5e5e5".into(),
            Color::DarkGray | Color::Indexed(8) => "#666666".into(),
            Color::LightRed | Color::Indexed(9) => "#f14c4c".into(),
            Color::White | Color::Indexed(15) => "#ffffff".into(),
            _ => dflt.into(),
        };
        let esc = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let style_of = |c: &ratatui::buffer::Cell| {
            let (mut fg, mut bg) = (css(c.fg, "#d8d0d0"), css(c.bg, "#0b0a0a"));
            if c.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            (fg, bg, c.modifier.contains(BOLD))
        };
        let mut out = String::from("<pre class=\"term\">");
        for y in 0..buf.area.height {
            let mut x = 0;
            while x < buf.area.width {
                let st = style_of(&buf[(x, y)]);
                let mut text = String::new();
                while x < buf.area.width && style_of(&buf[(x, y)]) == st {
                    let sym = buf[(x, y)].symbol();
                    text.push_str(if sym.is_empty() { " " } else { sym });
                    x += 1;
                }
                out.push_str(&format!(
                    "<span style=\"color:{};background:{}{}\">{}</span>",
                    st.0,
                    st.1,
                    if st.2 { ";font-weight:700" } else { "" },
                    esc(&text)
                ));
            }
            out.push('\n');
        }
        out.push_str("</pre>");
        out
    }

    pub(crate) fn page(title: &str, body: &str) -> String {
        format!(
            "<!doctype html><meta charset=\"utf-8\"><title>{title}</title><style>\
             html,body{{margin:0;background:#000}}\
             .term{{margin:0;padding:10px 12px;font:15px/1.3 'JetBrains Mono','DejaVu Sans Mono',monospace;font-variant-ligatures:none;color:#d8d0d0;background:#0b0a0a;display:inline-block}}\
             .grid{{display:grid;grid-template-columns:repeat(3,auto);gap:14px;padding:14px;background:#111;width:max-content}}\
             .grid .term{{font-size:12px;padding:6px 8px}}\
             .label{{font:600 13px 'DejaVu Sans',sans-serif;color:#bbb;margin:0 0 5px 2px}}\
             </style>{body}"
        )
    }

    #[test]
    fn on_screen_keyboard_is_drawn() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let mut app = demo_app("osk");
        app.modal = Some(Modal::TextEdit {
            title: "Search".into(),
            value: "zel".into(),
            target: crate::app::TextTarget::SgdbSearch,
            secret: false,
        });
        app.osk = Some(crate::osk::Osk {
            row: 1,
            col: 2,
            shift: false,
        });
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        term.draw(|f| draw(f, &mut app)).unwrap();
        let buf = term.backend().buffer().clone();
        let text: String = (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        if std::env::var_os("PK_PRINT").is_some() {
            println!("{text}");
        }
        for needle in ["zel", "Done (Start)", "⌫ (B)", "(A) Type"] {
            assert!(text.contains(needle), "{needle}");
        }
        let qrow = text.lines().find(|l| l.contains(" q ")).unwrap();
        assert!(qrow.contains(" w ") && qrow.contains(" p "));
    }

    /// An App with a small example library (ASCII pictures, no real runners).
    pub(crate) fn demo_app(tag: &str) -> App {
        let root = std::env::temp_dir().join(format!("pk-shot-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::new(crate::config::Paths::at(&root).unwrap(), tx);
        app.images = crate::images::Images::new(crate::config::ImageMode::Ascii, root.clone());
        app.controls = crate::controls::Controls::default();
        let games: [(&str, &[&str]); 9] = [
            ("Ashen Frontier", &["RPG", "Favorites"]),
            ("Bit Racer 98", &["Racing"]),
            ("Cinder Keep", &["RPG"]),
            ("Deep Signal", &["Favorites"]),
            ("Ember Tactics", &["Strategy"]),
            ("Hollow Lanterns", &["RPG"]),
            ("Neon Drift", &["Racing", "Favorites"]),
            ("Old Office Suite", &[]),
            ("Starfall Command", &["Strategy"]),
        ];
        for (i, (name, cats)) in games.iter().enumerate() {
            app.library.games.push(crate::library::Game {
                id: format!("g{i}"),
                name: name.to_string(),
                playtime_secs: 3600 * (i as u64 * 7 % 23),
                categories: cats.iter().map(|c| c.to_string()).collect(),
                ..Default::default()
            });
        }
        app.library.categories = ["Favorites", "RPG", "Racing", "Strategy"]
            .iter()
            .map(|c| c.to_string())
            .collect();
        app
    }

    #[test]
    #[ignore]
    fn readme_screens() {
        let Ok(dir) = std::env::var("PK_SCREEN_DIR") else {
            return;
        };
        let mut app = demo_app("readme");
        std::fs::write(
            format!("{dir}/desktop.html"),
            page("desktop", &screen_html(&mut app, 150, 40)),
        )
        .unwrap();
        app.ui_mode = crate::config::UiMode::TenFoot;
        std::fs::write(
            format!("{dir}/tenfoot.html"),
            page("tenfoot", &screen_html(&mut app, 150, 40)),
        )
        .unwrap();
        app.ui_mode = crate::config::UiMode::Desktop;
        // side menu focused on RPG, with Racing folded
        app.settings.collapsed = vec!["racing".into()];
        app.side_focus = true;
        app.side_sel = 6;
        app.dispatch(Action::Up);
        let shot = |app: &mut App, name: &str, w: u16, h: u16| {
            std::fs::write(
                format!("{dir}/{name}.html"),
                page(name, &screen_html(app, w, h)),
            )
            .unwrap();
        };
        shot(&mut app, "sidebar", 150, 40);
        app.side_focus = false;
        app.modal = Some(Modal::Options);
        shot(&mut app, "options", 150, 40);
        app.modal = None;
        app.open_form(Some("g0"));
        shot(&mut app, "form", 150, 40);
        // Adding an emulator: Linux runner and the list of installed apps.
        app.open_form(None);
        app.form.runner = app.runners.len();
        app.form.name = "DuckStation".into();
        app.form.path = "flatpak".into();
        app.form.args = "run org.duckstation.DuckStation".into();
        app.form.focus = crate::app::F_RUNNER;
        shot(&mut app, "form-linux", 150, 40);
        // One game for an emulator, and a folder of them.
        app.form.name = "Spyro the Dragon".into();
        app.form.rom =
            "/home/you/Games/PS1/Spyro the Dragon (USA)/Spyro the Dragon (USA).cue".into();
        app.form.focus = crate::app::F_ROM;
        shot(&mut app, "form-emulator", 150, 40);
        let rom = |name: &str, file: &str, discs| crate::roms::RomGame {
            name: name.into(),
            path: std::path::PathBuf::from("/home/you/Games/PS1").join(file),
            discs,
        };
        let games = vec![
            rom("Ape Escape", "Ape Escape (USA).chd", 1),
            rom("Crash Bandicoot", "Crash Bandicoot (USA).chd", 1),
            rom(
                "Final Fantasy VII",
                "Final Fantasy VII (USA) (Disc 1).chd",
                3,
            ),
            rom("Metal Gear Solid", "Metal Gear Solid (USA).m3u", 1),
            rom("Ridge Racer (Europe)", "Ridge Racer (Europe).chd", 1),
            rom("Ridge Racer (USA)", "Ridge Racer (USA).chd", 1),
            rom(
                "Spyro the Dragon",
                "Spyro the Dragon (USA)/Spyro the Dragon (USA).cue",
                1,
            ),
            rom(
                "The Legend of Dragoon",
                "Legend of Dragoon, The (USA) (Disc 1).chd",
                4,
            ),
            rom(
                "Tony Hawk's Pro Skater 2",
                "Tony Hawk's Pro Skater 2 (USA).chd",
                1,
            ),
        ];
        app.modal = Some(Modal::RomScan {
            emulator: crate::native::emulator("duckstation").unwrap(),
            picked: (0..games.len()).map(|i| i != 4).collect(),
            games,
            category: true,
            sel: 5,
        });
        shot(&mut app, "rom-scan", 150, 40);
        app.modal = None;
        let found =
            |name: &str, how: &'static str, exe: &str, args: &str, emu: Option<&'static str>| {
                crate::native::Found {
                    name: name.into(),
                    exe: exe.into(),
                    args: args.into(),
                    how,
                    emulator: emu,
                }
            };
        app.modal = Some(Modal::AppPick {
            found: vec![
                found(
                    "Dolphin",
                    "Flatpak",
                    "flatpak",
                    "run org.DolphinEmu.dolphin-emu",
                    Some("dolphin"),
                ),
                found(
                    "DuckStation",
                    "Flatpak",
                    "flatpak",
                    "run org.duckstation.DuckStation",
                    Some("duckstation"),
                ),
                found(
                    "PPSSPP",
                    "installed",
                    "/usr/bin/PPSSPPSDL",
                    "",
                    Some("ppsspp"),
                ),
                found(
                    "Flycast",
                    "AppImage",
                    "/home/you/Applications/flycast-x86_64.AppImage",
                    "",
                    Some("flycast"),
                ),
                found(
                    "PCSX2",
                    "AppImage",
                    "/home/you/Applications/pcsx2-v2.4-linux-x64-Qt.AppImage",
                    "",
                    Some("pcsx2"),
                ),
                found(
                    "RetroDeck",
                    "Flatpak",
                    "flatpak",
                    "run net.retrodeck.retrodeck",
                    None,
                ),
            ],
            sel: 1,
        });
        shot(&mut app, "app-pick", 150, 40);
        app.modal = None;
        // Saves: a Proton game with a found folder, an emulator with its memory cards
        {
            use crate::library::{SaveHow, SaveLoc};
            let base = app.paths.data.join("demo-saves");
            let mk = |rel: &str, files: &[(&str, usize)]| {
                let d = base.join(rel);
                std::fs::create_dir_all(&d).unwrap();
                for (n, size) in files {
                    let mut x: u32 = 0x9e37_79b9 ^ *size as u32;
                    let bytes: Vec<u8> = (0..*size)
                        .map(|_| {
                            x ^= x << 13;
                            x ^= x >> 17;
                            x ^= x << 5;
                            x as u8
                        })
                        .collect();
                    std::fs::write(d.join(n), bytes).unwrap();
                }
                d
            };
            let ember = mk(
                "pfx/drive_c/users/steamuser/Saved Games/Ember Tactics",
                &[
                    ("campaign1.sav", 412_000),
                    ("campaign2.sav", 388_000),
                    ("settings.ini", 900),
                ],
            );
            let cards = mk(
                "duckstation/memcards",
                &[
                    ("shared_card_1.mcd", 131_072),
                    ("shared_card_2.mcd", 131_072),
                ],
            );
            let states = mk("duckstation/savestates", &[("SLUS-00594_1.sav", 2_400_000)]);
            let cinder = mk(
                "pfx2/drive_c/users/steamuser/AppData/Roaming/CinderKeep",
                &[("profile.dat", 52_000)],
            );
            let loc = |p: &std::path::Path, label: &str, how| SaveLoc {
                path: p.to_path_buf(),
                label: label.into(),
                how,
            };
            app.library.games[4].saves = vec![loc(&ember, "Ember Tactics", SaveHow::Found)];
            app.library.games[2].saves = vec![loc(&cinder, "CinderKeep", SaveHow::Found)];
            app.library.games[6].saves = vec![
                loc(&cards, "DuckStation Memory cards", SaveHow::Preset),
                loc(&states, "DuckStation Save states", SaveHow::Preset),
            ];
            app.library.games[6].no_auto_backup = false;
            // Backups made over the past week (renamed to earlier times).
            let aged = |g: &crate::library::Game, kind: &str, days_ago: u64| {
                let dir = crate::saves::backups_dir(&app.saves_base(), g);
                let b = crate::saves::backup(g, &dir, kind).unwrap();
                let t = b.time - days_ago * 86_400 - 3_700 * days_ago;
                std::fs::rename(&b.path, dir.join(format!("{}-{}.zip", t, kind))).unwrap();
            };
            aged(&app.library.games[4], "manual", 6);
            aged(&app.library.games[4], "auto", 2);
            aged(&app.library.games[4], "auto", 0);
            aged(&app.library.games[6], "auto", 1);
            app.screen = Screen::Library;
            app.open_saves();
            app.dispatch(Action::Down);
            app.dispatch(Action::Down);
            shot(&mut app, "saves", 150, 40);
            app.detail_id = app.library.games[4].id.clone();
            app.saves_return = Screen::Saves;
            app.open_page(Screen::GameSaves);
            let rows = app.page_rows();
            app.page_sel = rows
                .iter()
                .position(|r| *r == crate::gamecfg::PageRow::Backup(0))
                .unwrap();
            shot(&mut app, "game-saves", 150, 40);
            app.screen = Screen::Library;
        }
        app.open_categories(Some(vec!["RPG".into(), "Favorites".into()]));
        shot(&mut app, "categories", 150, 40);
        app.modal = None;
        app.screen = Screen::Library;
        app.settings.collapsed.clear();
        // the Themes screen, editing a custom theme
        {
            let dir = std::env::temp_dir().join(format!("pk-shot-themes-{}", std::process::id()));
            let mut sunset = crate::theme::source("entropy");
            sunset.name = "sunset";
            sunset.accent = ratatui::style::Color::Rgb(0xe0, 0x60, 0x3a);
            sunset.bright = ratatui::style::Color::Rgb(0xff, 0x9a, 0x6c);
            sunset.dark = ratatui::style::Color::Rgb(0x3b, 0x18, 0x0a);
            sunset.select_bg = sunset.dark;
            sunset.mid = ratatui::style::Color::Rgb(0x8a, 0x38, 0x14);
            sunset.border = sunset.mid;
            crate::theme::save(&dir, &sunset).unwrap();
            app.theme = crate::theme::by_name("sunset");
            app.open_themes();
            app.theme_sel = app
                .theme_rows()
                .iter()
                .position(|r| *r == crate::themecfg::ThemeRow::Color(crate::theme::Slot::Accent))
                .unwrap();
            shot(&mut app, "themes-editor", 150, 40);
            crate::theme::delete(&dir, "sunset").unwrap();
            let _ = std::fs::remove_dir_all(dir);
            app.theme = crate::theme::all()[0];
            app.screen = Screen::Library;
        }
        // every theme, same screen, smaller
        let mut grid = String::from("<div class=\"grid\">");
        for t in crate::theme::all() {
            app.theme = t;
            grid.push_str(&format!(
                "<div><div class=\"label\">{}</div>{}</div>",
                t.name,
                screen_html(&mut app, 100, 24)
            ));
        }
        grid.push_str("</div>");
        app.theme = crate::theme::all()[0];
        std::fs::write(format!("{dir}/themes.html"), page("themes", &grid)).unwrap();
        app.sel = 0;
        app.open_details();
        std::fs::write(
            format!("{dir}/details.html"),
            page("details", &screen_html(&mut app, 150, 40)),
        )
        .unwrap();
        // Proton options and Mods, with a launch option, variables and overrides set
        let id = app.detail_id.clone();
        if let Some(g) = app.library.get_mut(&id) {
            g.runner_kind = crate::runners::RunnerKind::Proton;
            g.exe = "/games/Arcadia/Arcadia.exe".into();
            g.prefix = "/home/you/.local/share/play_killer/prefixes/arcadia".into();
            g.env = vec![
                library::EnvVar {
                    key: "DXVK_ASYNC".into(),
                    value: "1".into(),
                },
                library::EnvVar {
                    key: "PROTON_ENABLE_WAYLAND".into(),
                    value: "1".into(),
                },
            ];
            g.set_dll_override("dinput8", Some(library::DllMode::NativeBuiltin));
            g.set_dll_override("d3d9", Some(library::DllMode::Builtin));
            g.launch_options = vec![library::LaunchOption {
                name: "Arcadia (script extender)".into(),
                exe: "/games/Arcadia/arcadia_se_loader.exe".into(),
                args: String::new(),
            }];
        }
        shot(&mut app, "details-mods", 150, 40);
        if let Some(g) = app.library.get_mut(&app.detail_id.clone()) {
            g.tools.gamemode = true;
            g.tools.mangohud = true;
        }
        app.open_page(Screen::GameOpts);
        app.page_sel = app
            .page_rows()
            .iter()
            .position(|r| *r == crate::gamecfg::PageRow::Tool(crate::tools::Tool::MangoHud))
            .unwrap();
        shot(&mut app, "gameopts", 150, 40);
        app.open_page(Screen::Mods);
        app.page_loaders = vec!["dinput8".into(), "dxgi".into()];
        let file = |d: &str| crate::mods::ModFile {
            src: d.into(),
            dst: d.into(),
        };
        app.page_mods.mods = vec![
            crate::mods::Mod {
                id: "a".into(),
                name: "HD Texture Pack".into(),
                source: "HD Texture Pack-1204-2-1-1712345678.7z".into(),
                enabled: true,
                files: (0..214).map(|i| file(&format!("Data/t{i}.dds"))).collect(),
                ..Default::default()
            },
            crate::mods::Mod {
                id: "b".into(),
                name: "Ultrawide Fix".into(),
                source: "UltrawideFix.zip".into(),
                enabled: true,
                files: vec![file("dinput8.dll"), file("scripts/UltrawideFix.asi")],
                ..Default::default()
            },
            crate::mods::Mod {
                id: "c".into(),
                name: "Old UI".into(),
                source: "Old UI".into(),
                enabled: false,
                files: vec![file("Data/ui.pak")],
                ..Default::default()
            },
        ];
        app.page_mods.root = Some("/games/Arcadia".into());
        app.page_sel = 5;
        shot(&mut app, "mods", 150, 40);
        app.modal = Some(Modal::ModInstall {
            game_id: id.clone(),
            staged: crate::mods::Staged {
                id: "s".into(),
                name: "Better Lighting".into(),
                source: "Better Lighting-3321-1-4-1716000000.zip".into(),
                files: 37,
                top: vec!["Better Lighting/".into()],
                wrapper: Some("Better Lighting".into()),
                inside: vec!["Data/".into(), "dxgi.dll".into(), "reshade-shaders/".into()],
                strip_default: true,
                fomod: false,
            },
            strip: true,
            sel: 0,
        });
        shot(&mut app, "mod-install", 150, 40);
        app.modal = None;
        app.page_mods = Default::default();
        app.modal = Some(Modal::Runtimes {
            id: id.clone(),
            checked: (0..crate::gamecfg::RUNTIMES.len())
                .map(|i| i < 2 || i == 4)
                .collect(),
            sel: 4,
        });
        app.screen = Screen::GameOpts;
        shot(&mut app, "runtimes", 150, 40);
        app.modal = None;
        app.screen = Screen::Details;
        app.ui_mode = crate::config::UiMode::TenFoot;
        shot(&mut app, "details-tenfoot", 150, 40);
        app.ui_mode = crate::config::UiMode::Desktop;
    }

    #[test]
    fn placeholder_sizes() {
        for (w, h) in [(8, 4), (18, 9), (20, 13), (30, 22), (3, 1)] {
            let art = placeholder_art("Some Game Title", w, h, &crate::theme::all()[0], true);
            assert!(art.len() <= h as usize);
            for l in art {
                assert!(l.width() <= w as usize, "{}x{}", w, h);
            }
        }
    }
}
