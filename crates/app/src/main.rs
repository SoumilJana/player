// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    select_renderer()?;
    let window = MainWindow::new()?;
    window.set_app_name(player_core::APP_NAME.into());
    window.set_notice(player_core::NOTICE.into());
    window.run()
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
