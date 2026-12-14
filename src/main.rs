#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod fs;
mod i18n;
mod model;
mod ui;
mod win;

use crate::app::VeloApp;
use crate::config::AppConfig;
use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    win::enable_dpi_awareness();

    let launch_target = win::hotkey_ipc::parse_cli_launch_target(std::env::args());
    if let Some(ref target) = launch_target {
        if win::hotkey_ipc::try_forward_to_existing_instance(target) {
            return Ok(());
        }
    }

    let (cfg, cfg_path) = AppConfig::load_portable();
    let title = i18n::strings(cfg.language).app_title;
    let initial_size = [
        cfg.window_size[0].clamp(820.0, 3840.0),
        cfg.window_size[1].clamp(500.0, 2160.0),
    ];

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(initial_size)
            .with_min_inner_size([820.0, 500.0])
            .with_icon(Arc::new(ui::icons::generate_app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "Velo",
        native_options,
        Box::new(move |cc| Ok(Box::new(VeloApp::new(cc, cfg, cfg_path, launch_target)))),
    )
}
