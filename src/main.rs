#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod app_icon_art;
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

    let new_window = std::env::args().any(|a| a.eq_ignore_ascii_case("--new-window"));
    let launch_target = win::hotkey_ipc::parse_cli_launch_target(std::env::args());
    if !new_window {
        if let Some(ref target) = launch_target {
            if win::hotkey_ipc::try_forward_to_existing_instance(target) {
                return Ok(());
            }
        } else if win::hotkey_ipc::try_summon_existing_instance() {
            return Ok(());
        }
    }

    let (cfg, config_store) = AppConfig::load_portable();
    let title = i18n::strings(cfg.language).app_title;
    let sanitize_dim = |v: f32, default: f32, min: f32, max: f32| -> f32 {
        if v.is_finite() {
            v.clamp(min, max)
        } else {
            default
        }
    };
    let initial_size = [
        sanitize_dim(cfg.window_size[0], 1360.0, 820.0, 3840.0),
        sanitize_dim(cfg.window_size[1], 840.0, 500.0, 2160.0),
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
        Box::new(move |cc| Ok(Box::new(VeloApp::new(cc, cfg, config_store, launch_target)))),
    )
}
