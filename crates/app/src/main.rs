// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::rc::Rc;
use std::time::Duration;

use player_core::audio::{PlayState, Player, Status, display_name};

slint::include_modules!();

/// How often the screen asks the engine for the position. Only changed values cause a redraw.
const UI_REFRESH: Duration = Duration::from_millis(250);

fn main() -> Result<(), slint::PlatformError> {
    select_renderer()?;
    let window = MainWindow::new()?;
    window.set_app_name(player_core::APP_NAME.into());
    window.set_notice(player_core::NOTICE.into());

    let player = match Player::new() {
        Ok(p) => Rc::new(p),
        Err(e) => {
            // The window still opens, so the user sees why nothing can play.
            window.set_status_text(format!("{e}").into());
            return window.run();
        }
    };
    player.set_volume(window.get_volume() / 100.0);
    wire_callbacks(&window, &player);

    // Files given on the command line: the first plays, the second is queued.
    let mut args = std::env::args().skip(1);
    if let Some(first) = args.next() {
        player.load(&first, true);
        player.queue_next(args.next().as_deref());
    }

    let timer = slint::Timer::default();
    let weak = window.as_weak();
    let p = Rc::clone(&player);
    timer.start(slint::TimerMode::Repeated, UI_REFRESH, move || {
        if let Some(w) = weak.upgrade() {
            show_status(&w, &p.status());
        }
    });
    window.run()
}

fn wire_callbacks(window: &MainWindow, player: &Rc<Player>) {
    let p = Rc::clone(player);
    window.on_play_now(move |input| {
        if !input.trim().is_empty() {
            p.load(&input, true);
        }
    });
    let p = Rc::clone(player);
    window.on_play_next(move |input| p.queue_next(Some(&input)));
    let p = Rc::clone(player);
    window.on_toggle_play(move || p.toggle());
    let p = Rc::clone(player);
    window.on_stop(move || p.stop());
    let p = Rc::clone(player);
    window.on_seek(move |secs| p.seek(f64::from(secs)));
    let p = Rc::clone(player);
    window.on_volume_changed(move |v| p.set_volume(v / 100.0));
}

fn show_status(w: &MainWindow, s: &Status) {
    let name = s.current.as_deref().map(display_name);
    w.set_now_playing(name.unwrap_or("Nothing playing").into());
    w.set_up_next(s.next.as_deref().map(display_name).unwrap_or("").into());
    w.set_playing(s.state == PlayState::Playing);
    w.set_has_track(s.current.is_some() || s.state == PlayState::Ended);
    let duration = s.duration_secs.unwrap_or(0.0);
    w.set_duration(duration.max(1.0) as f32);
    if !w.get_dragging() {
        w.set_position(s.position_secs as f32);
    }
    let total = s.duration_secs.map_or_else(|| "--:--".to_owned(), clock);
    w.set_time_text(format!("{} / {total}", clock(s.position_secs)).into());
    let text = match (&s.state, &s.error) {
        (_, Some(e)) => e.clone(),
        (PlayState::Ended, None) => "Finished".to_owned(),
        _ => String::new(),
    };
    w.set_status_text(text.into());
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Slint's software renderer by default (rule B1): measured on Windows, an idle window used ~25 MB working set versus
/// ~96 MB with the OpenGL renderer, both at 0% CPU. `SLINT_BACKEND` (e.g. `winit-femtovg`) still overrides it.
fn select_renderer() -> Result<(), slint::PlatformError> {
    if std::env::var_os("SLINT_BACKEND").is_some() {
        return Ok(());
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
}
