#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotation;
mod app;
mod capture;
mod clipboard;
mod config;
mod platform;
mod render;
mod tray_hotkeys;
mod ui;

use app::RustSnipApp;
use egui::{IconData, Pos2, Vec2, ViewportBuilder};
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    let launched_minimized = std::env::args().any(|a| a == "--minimized" || a == "--silent");
    let Some(_single_instance) = platform::acquire_single_instance(!launched_minimized) else {
        // Another RustSnip instance is already running (and has been signaled to show its panel).
        return Ok(());
    };

    platform::init_dpi_awareness();

    let (rgba, width, height) = render::generate_app_icon_rgba();
    let icon = Arc::new(IconData {
        rgba,
        width,
        height,
    });

    // Root viewport acts as an invisible 1x1 off-screen daemon host so closing the main panel,
    // overlay, or any pin window never terminates the tray resident process.
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("RustSnip_Daemon")
            .with_decorations(false)
            .with_transparent(true)
            .with_taskbar(false)
            .with_resizable(false)
            .with_mouse_passthrough(true)
            .with_inner_size(Vec2::splat(1.0))
            .with_position(Pos2::new(-20000.0, -20000.0))
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "RustSnip",
        options,
        Box::new(|cc| Ok(Box::new(RustSnipApp::new(cc)))),
    )
}
