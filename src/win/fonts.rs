use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::sync::Arc;

/// Loads crisp Windows system fonts (Traditional/Simplified Chinese, Japanese, and Latin)
/// directly from C:\Windows\Fonts so the standalone .exe adds 0 KB of embedded font bloat.
pub fn configure_windows_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let font_dir = PathBuf::from(win_dir).join("Fonts");

    // Load CJK fonts as ordered fallbacks so ZH-TW, ZH-CN, JA, and EN all render cleanly
    let ui_candidates = [
        ("msjh", "msjh.ttc"),       // Traditional Chinese (Microsoft JhengHei)
        ("msjh_ttf", "msjh.ttf"),
        ("msyh", "msyh.ttc"),       // Simplified Chinese (Microsoft YaHei)
        ("yugothic", "YuGothM.ttc"), // Japanese (Yu Gothic Medium)
        ("meiryo", "meiryo.ttc"),
        ("segoeui", "segoeui.ttf"),
    ];

    let mut loaded_ui_keys = Vec::new();
    for (key, file) in ui_candidates {
        if loaded_ui_keys.len() >= 2 {
            // Two fonts (e.g. msjh + msyh/yugothic) cover ZH-TW/CN/JA/EN without excessive RAM
            break;
        }
        let path = font_dir.join(file);
        if let Ok(bytes) = std::fs::read(&path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            loaded_ui_keys.push(key.to_owned());
        }
    }

    // Crisp monospace font for dates, sizes, and paths
    let mono_candidates = [("consola", "consola.ttf"), ("lucon", "lucon.ttf")];
    let mut loaded_mono = None;
    for (key, file) in mono_candidates {
        let path = font_dir.join(file);
        if let Ok(bytes) = std::fs::read(&path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            loaded_mono = Some(key.to_owned());
            break;
        }
    }

    if !loaded_ui_keys.is_empty() {
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            for (idx, k) in loaded_ui_keys.iter().enumerate() {
                family.insert(idx, k.clone());
            }
        }
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            for k in &loaded_ui_keys {
                family.push(k.clone());
            }
        }
    }

    if let Some(mono_key) = loaded_mono {
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, mono_key);
        }
    }

    ctx.set_fonts(fonts);
}
