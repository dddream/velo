//! Temporary navigation row for Alt. Keep the rightmost four toolbar buttons
//! fixed and duplicate sidebar actions here so a scrolled sidebar loses none.
use super::{AppAction, Palette, PaneId, Path, Strings};
use eframe::egui::{self, pos2, vec2, Align2, FontId, Pos2, Rect, Sense, Ui};

const KEYS: [&str; 6] = ["D", "N", "M", "A", "W", "T"];
const CAP: egui::Vec2 = vec2(18.0, 17.0);

pub(in crate::ui) fn paint_keycap(ui: &Ui, pal: &Palette, center: Pos2, key: &str) {
    let rect = Rect::from_center_size(center, CAP);
    if ui.clip_rect().contains_rect(rect) {
        ui.painter().rect_filled(rect, 4.0, pal.accent);
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            key,
            FontId::monospace(12.0),
            pal.bg_base,
        );
    }
}

pub(super) fn icon_key(ui: &Ui, pal: &Palette, button: Rect, key: &str) {
    // Leave the shelf count at the top right and stay within the toolbar's
    // bottom margin even on hosts with a tighter clip than the main panel.
    let center = pos2(
        button.right() - 7.0,
        (button.bottom() - 4.0).min(ui.clip_rect().bottom() - CAP.y * 0.5),
    );
    paint_keycap(ui, pal, center, key);
}

fn tool_action(index: usize, dir: &Path, classic: bool) -> AppAction {
    match index {
        0 => AppAction::OpenDriveSwitcher,
        1 => AppAction::OpenNetwork,
        2 => AppAction::OpenTreemap(dir.to_path_buf()),
        3 => AppAction::FindTab,
        4 => AppAction::OpenWorkspaces,
        5 if classic => AppAction::OpenPowerShell(dir.to_path_buf()),
        5 => AppAction::OpenTerminal(dir.to_path_buf()),
        _ => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut Ui,
    pal: &Palette,
    t: &Strings,
    pane: PaneId,
    dir: &Path,
    (active, count): (usize, usize),
    classic: bool,
    actions: &mut Vec<AppAction>,
) {
    let space = ui.spacing().item_spacing.x;
    let width = (ui.available_width() - 4.0 * (28.0 + space)).max(0.0);
    let (id, row) = ui.allocate_space(vec2(width, 30.0));
    let tips = [
        t.drive_switcher_title,
        t.network,
        t.treemap,
        t.find_tab,
        t.workspaces,
        if classic {
            "PowerShell"
        } else {
            t.ctx_open_terminal
        },
    ];
    let mut labels = t.alt_tools;
    if classic {
        labels[5] = "PowerShell";
    }

    let p = ui.painter();
    let alt = Rect::from_min_size(row.min + vec2(0.0, 4.0), vec2(34.0, 22.0));
    p.rect_filled(alt, 5.0, pal.accent_soft);
    p.text(
        alt.center(),
        Align2::CENTER_CENTER,
        "Alt",
        FontId::monospace(12.0),
        pal.accent,
    );

    let tab_w = if width > 800.0 { 30.0 } else { 24.0 };
    let tabs_left = row.right() - tab_w * 4.0;
    let tool_space = tabs_left - alt.right() - 18.0 - 5.0 * space;
    // Measure the selected language. Use short labels at small widths, then
    // keycaps with full tooltips if a custom font or zoom prevents a fit.
    let captions = [(tips, 12.0), (labels, 12.0), (labels, 11.0), (labels, 10.0)]
        .into_iter()
        .find_map(|(captions, size)| {
            let text = captions
                .map(|s| p.layout_no_wrap(s.into(), FontId::proportional(size), pal.text_primary));
            let total = text.iter().map(|g| g.size().x + CAP.x + 13.0).sum::<f32>();
            (total <= tool_space).then_some((text, total))
        });
    let extra = captions.as_ref().map_or(0.0, |(_, total)| {
        ((tool_space - total) / KEYS.len() as f32).min(22.0)
    });
    let mut x = alt.right() + 6.0;
    for (i, key) in KEYS.into_iter().enumerate() {
        let text = captions.as_ref().map(|(g, _)| &g[i]);
        let w = text.map_or(tool_space / KEYS.len() as f32, |g| {
            g.size().x + CAP.x + 13.0 + extra
        });
        let rect = Rect::from_min_size(pos2(x, row.top() + 1.0), vec2(w, 28.0));
        let resp = ui.interact(rect, id.with(key), Sense::click());
        if resp.hovered() || resp.is_pointer_button_down_on() {
            p.rect_filled(rect, 5.0, pal.row_hover);
        }
        let center = if let Some(g) = text {
            let left = rect.left() + 4.0 + extra * 0.5;
            p.galley(
                pos2(left + CAP.x + 5.0, rect.center().y - g.size().y * 0.5),
                g.clone(),
                pal.text_primary,
            );
            pos2(left + CAP.x * 0.5, rect.center().y)
        } else {
            rect.center()
        };
        paint_keycap(ui, pal, center, key);
        if resp
            .on_hover_text(format!("{} (Alt+{key})", tips[i]))
            .clicked()
        {
            actions.push(tool_action(i, dir, classic));
        }
        x = rect.right() + space;
    }

    for (index, key) in ["1", "2", "3", "4"].into_iter().enumerate() {
        let center = pos2(tabs_left + (index as f32 + 0.5) * tab_w, row.center().y);
        let rect = Rect::from_center_size(center, vec2(tab_w - 2.0, 26.0));
        let enabled = index < count;
        let resp = ui.interact(
            rect,
            id.with(key),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let selected = enabled && index == active;
        let bg = if selected {
            pal.accent
        } else if resp.hovered() && enabled {
            pal.row_hover
        } else {
            pal.bg_input
        };
        let fg = if selected {
            pal.bg_base
        } else if enabled {
            pal.accent
        } else {
            pal.text_muted
        };
        p.rect_filled(rect, 5.0, bg);
        p.text(
            center,
            Align2::CENTER_CENTER,
            key,
            FontId::monospace(12.0),
            fg,
        );
        if enabled
            && resp
                .on_hover_text(format!("{} (Alt+{key})", t.hk_nav_tab_jump))
                .clicked()
        {
            actions.push(AppAction::SwitchTab { pane, index });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ThemeMode;
    use crate::i18n::{strings, Language};
    use crate::model::ViewMode;
    use crate::ui::toolbar::{show_toolbar, ToolbarState};

    #[test]
    fn keycaps_fit_the_minimum_window_in_each_language_and_profile() {
        let ctx = egui::Context::default();
        let pal = Palette::for_mode(ThemeMode::VeloDark);
        for lang in Language::ALL {
            for classic in [false, true] {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820.0, 500.0))),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    egui::TopBottomPanel::top("test_alt")
                        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 7)))
                        .exact_height(44.0)
                        .show(ctx, |ui| {
                            show_toolbar(
                                ui,
                                &pal,
                                strings(lang),
                                PaneId::Right,
                                Path::new(r"C:\photos"),
                                false,
                                true,
                                true,
                                true,
                                None,
                                None,
                                true,
                                false,
                                false,
                                ViewMode::Photos,
                                false,
                                false,
                                12,
                                false,
                                0,
                                &mut ToolbarState::default(),
                                (1, 2),
                                true,
                                classic,
                                &mut Vec::new(),
                            );
                        });
                });
                let mut shown = Vec::new();
                for clipped in &output.shapes {
                    if let egui::Shape::Text(text) = &clipped.shape {
                        let bounds = Rect::from_min_size(text.pos, text.galley.size());
                        assert!(
                            clipped.clip_rect.contains_rect(bounds),
                            "{:?}",
                            text.galley.text()
                        );
                        shown.push(text.galley.text());
                    }
                }
                for key in [
                    "Alt", "D", "N", "M", "A", "W", "T", "I", "S", "1", "2", "3", "4",
                ] {
                    assert!(shown.contains(&key), "{lang:?} {key} missing: {shown:?}");
                }
                assert!(
                    shown.contains(&strings(lang).network)
                        || shown.contains(&strings(lang).alt_tools[1])
                );
            }
        }
    }

    #[test]
    fn terminal_button_keeps_the_active_directory_and_profile() {
        let dir = Path::new(r"D:\photos");
        assert!(matches!(tool_action(5, dir, false), AppAction::OpenTerminal(p) if p == dir));
        assert!(matches!(tool_action(5, dir, true), AppAction::OpenPowerShell(p) if p == dir));
    }
}
