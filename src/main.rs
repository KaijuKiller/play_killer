//! play_killer — a terminal game & application launcher for Windows programs via Wine / Proton.

// Without the SDL3 backend the in-game remapper (engine, virtual devices) is compiled out,
// so its code is unused in those builds.
#![cfg_attr(
    not(all(target_os = "linux", feature = "controller")),
    allow(dead_code, unused_imports)
)]

mod app;
mod config;
mod controller;
mod controls;
mod diagnose;
mod distro;
mod downloads;
mod emu;
mod gamecfg;
mod images;
mod library;
mod mapper;
mod mapperd;
mod mods;
mod native;
mod roms;
mod runners;
mod saves;
mod savescfg;
mod sgdb;
mod theme;
mod themecfg;
mod tools;
mod ui;
mod vdev;

use anyhow::Result;
use app::{Action, App};
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::Terminal;
use std::io::{self, Stdout};
use std::sync::mpsc;
use std::time::Duration;

const HELP: &str = "play_killer — terminal launcher for Windows games & apps (Wine / Proton)

USAGE:
    play_killer [--tenfoot | --desktop] [--ascii]

OPTIONS:
    --tenfoot     start in the 10-foot (TV / controller) UI
    --desktop     start in the desktop UI
    --ascii       never use inline images (ASCII art only) for this session
    -h, --help    show this help
    -V, --version show version

KEYS:
    arrows/hjkl move   Enter open   Esc back   A add   / search   E edit
    O options   P Proton downloads   C customize cover   F2 toggle 10-foot/desktop UI   Q quit
    [ ] previous/next category   F3 show/hide the side menu (desktop UI)
    (all of these can be remapped in Options › Controls & presets)

ENVIRONMENT:
    PLAY_KILLER_HOME   keep all config/data/cache under this directory
    PLAY_KILLER_IMGCAT 1/0 to force inline images on/off
    PLAY_KILLER_COLORS 256/truecolor to force the colour depth
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|a| a == "--mapper").unwrap_or(false) {
        // Helper process started by the launcher while a remapped game runs.
        std::process::exit(mapperd::run(&args[1..]));
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{}", HELP);
        return Ok(());
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("play_killer {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let paths = config::Paths::new()?;
    let (tx, rx) = mpsc::channel();
    theme::detect();
    let theme_errors = theme::load(&paths.config.join("themes"));
    let mut app = App::new(paths, tx);
    if theme::no_color_env() {
        app.theme = theme::by_name("no-color");
    }
    if !theme_errors.is_empty() {
        app.error("Some theme files couldn't be read", theme_errors.join("\n"));
    }
    for a in &args {
        match a.as_str() {
            "--tenfoot" | "--10ft" => app.ui_mode = config::UiMode::TenFoot,
            "--desktop" => app.ui_mode = config::UiMode::Desktop,
            "--ascii" => {
                app.images = images::Images::new(config::ImageMode::Ascii, app.paths.cache.clone())
            }
            other => {
                eprintln!("unknown argument: {}\n\n{}", other, HELP);
                std::process::exit(2);
            }
        }
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_hook(info);
    }));
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    terminal.hide_cursor()?;

    let res = run(&mut terminal, &mut app, rx);
    restore_terminal();
    res
}

fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        DisableMouseCapture,
        LeaveAlternateScreen,
        ratatui::crossterm::cursor::Show
    );
}

fn run(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &mut App,
    rx: mpsc::Receiver<app::AppEvent>,
) -> Result<()> {
    let mut pad: Option<controller::Controller> = None;
    let mut pad_failed = false;
    let mut last_sig = 0u64;
    let mut had_images = false;

    loop {
        // Bring the SDL controller up/down to match the setting.
        if app.controller_suspended {
            // The in-game mapper owns the controller until the game exits.
            pad = None;
            app.pad_status = Default::default();
            app.pad_state = Default::default();
        }
        if app.controller_restart {
            app.controller_restart = false;
            pad = None;
            pad_failed = false;
        }
        if app.settings.controller && pad.is_none() && !pad_failed && !app.controller_suspended {
            match controller::Controller::new(&app.controls.tuning) {
                Ok(c) => pad = Some(c),
                Err(e) => {
                    pad_failed = true;
                    app.controller_info = Some(format!("unavailable: {}", e));
                }
            }
        } else if !app.settings.controller && pad.is_some() {
            pad = None;
            app.controller_info = None;
        } else if !app.settings.controller {
            pad_failed = false;
        }
        if let Some(c) = pad.as_mut() {
            c.set_gyro(app.screen == app::Screen::Controls && app.ctl_tab == 1);
            app.pad_state = c.state();
            app.pad_status = c.status();
            app.controller_info = Some(match (app.pad_status.count, &app.pad_status.name) {
                (0, _) => "no controller connected".into(),
                (_, Some(n)) => n.clone(),
                (n, None) => format!("{} connected", n),
            });
        } else if !app.controller_suspended {
            app.pad_status = Default::default();
        }

        terminal.draw(|f| ui::draw(f, app))?;

        // Inline images live outside ratatui's buffer: re-emit only when the layout changes.
        let size = terminal.size()?;
        let sig = images::signature(
            &app.placements,
            (
                size.width,
                size.height,
                app.theme.name,
                app.ui_mode == config::UiMode::TenFoot,
            ),
        );
        if sig != last_sig {
            let has_images = !app.placements.is_empty();
            if had_images || has_images {
                terminal.clear()?;
                terminal.draw(|f| ui::draw(f, app))?;
            }
            if has_images {
                app.images.emit(terminal.backend_mut(), &app.placements)?;
            }
            had_images = has_images;
            last_sig = sig;
        }

        if event::poll(Duration::from_millis(33))? {
            loop {
                match event::read()? {
                    Event::Key(k) if k.kind != KeyEventKind::Release => app.on_key(k),
                    Event::Mouse(m) => match m.kind {
                        MouseEventKind::Down(MouseButton::Left) => {
                            app.dispatch(Action::Click(m.column, m.row))
                        }
                        MouseEventKind::ScrollUp => app.dispatch(Action::ScrollUp(m.column, m.row)),
                        MouseEventKind::ScrollDown => {
                            app.dispatch(Action::ScrollDown(m.column, m.row))
                        }
                        MouseEventKind::Down(MouseButton::Right) => {
                            app.dispatch(Action::RightClick(m.column, m.row))
                        }
                        _ => {}
                    },
                    Event::Resize(..) => last_sig = 0,
                    _ => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        if let Some(c) = pad.as_mut() {
            let tuning = app.controls.tuning.clone();
            for sig in c.poll(&tuning) {
                app.on_pad(sig);
            }
        }
        while let Ok(ev) = rx.try_recv() {
            app.on_event(ev);
        }
        app.tick();
        if app.quit {
            return Ok(());
        }
    }
}
