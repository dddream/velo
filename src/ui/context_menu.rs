use crate::i18n::Strings;
use crate::model::{PaneId, TagColor, ViewMode};
use crate::ui::AppAction;
use eframe::egui;
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_arguments)]
pub fn show_file_context_menu(
    ui: &mut egui::Ui,
    t: &Strings,
    pane: PaneId,
    current_dir: &Path,
    selected_paths: &[PathBuf],
    single_is_dir: bool,
    clicked_item: Option<&Path>,
    dual_pane: bool,
    has_clip_files: bool,
    view_mode: ViewMode,
    actions: &mut Vec<AppAction>,
) {
    ui.set_min_width(210.0);

    if let Some(item) = clicked_item {
        if single_is_dir {
            if ui.button(t.ctx_open_folder).clicked() {
                actions.push(AppAction::Navigate {
                    pane,
                    path: item.to_path_buf(),
                    select_item: None,
                });
                ui.close_menu();
            }
            if ui.button(t.open_in_new_tab).clicked() {
                actions.push(AppAction::NewTab {
                    pane,
                    path: Some(item.to_path_buf()),
                });
                ui.close_menu();
            }
            if dual_pane && ui.button(t.ctx_open_other_pane).clicked() {
                actions.push(AppAction::OpenInOtherPane(item.to_path_buf()));
                ui.close_menu();
            }
            if ui.button(t.ctx_pin_favorite).clicked() {
                actions.push(AppAction::PinFavorite(item.to_path_buf()));
                ui.close_menu();
            }
        } else if selected_paths.len() == 1 {
            if ui.button(t.ctx_open_default).clicked() {
                actions.push(AppAction::OpenPath(item.to_path_buf()));
                ui.close_menu();
            }
            if ui.button(t.ctx_quick_look).clicked() {
                actions.push(AppAction::OpenQuickLook(pane));
                ui.close_menu();
            }
            let ext_low = item
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext_low.as_str(), "exe" | "msi" | "bat" | "cmd" | "ps1") {
                if ui.button(t.ctx_run_as_admin).clicked() {
                    actions.push(AppAction::RunAsAdmin(item.to_path_buf()));
                    ui.close_menu();
                }
            }
            if matches!(ext_low.as_str(), "zip" | "cbz") {
                ui.separator();
                if ui.button(t.ctx_extract_here).clicked() {
                    actions.push(AppAction::ExtractZip {
                        pane,
                        zip_path: item.to_path_buf(),
                        into_subdir: false,
                    });
                    ui.close_menu();
                }
                if ui.button(t.ctx_extract_folder).clicked() {
                    actions.push(AppAction::ExtractZip {
                        pane,
                        zip_path: item.to_path_buf(),
                        into_subdir: true,
                    });
                    ui.close_menu();
                }
            }
        }

        ui.separator();

        if ui.button(t.ctx_copy).clicked() {
            actions.push(AppAction::CopySelected(pane));
            ui.close_menu();
        }
        if ui.button(t.ctx_cut).clicked() {
            actions.push(AppAction::CutSelected(pane));
            ui.close_menu();
        }
        if ui.button(t.ctx_add_shelf).clicked() {
            actions.push(AppAction::AddToShelf(selected_paths.to_vec()));
            ui.close_menu();
        }
        if ui.button(t.ctx_compress_zip).clicked() {
            actions.push(AppAction::CompressToZip {
                pane,
                paths: selected_paths.to_vec(),
            });
            ui.close_menu();
        }
        if ui
            .add_enabled(has_clip_files, egui::Button::new(t.ctx_paste))
            .clicked()
        {
            actions.push(AppAction::PasteInto(pane));
            ui.close_menu();
        }

        ui.separator();

        if selected_paths.len() == 1 && ui.button(t.ctx_rename).clicked() {
            actions.push(AppAction::StartInlineRename(pane));
            ui.close_menu();
        }
        let batch_label = if selected_paths.len() > 1 {
            format!("{} ({})", t.ctx_batch_rename, selected_paths.len())
        } else {
            t.ctx_batch_rename.to_string()
        };
        if ui.button(batch_label).clicked() {
            actions.push(AppAction::OpenBatchRename(pane));
            ui.close_menu();
        }

        let selected_dirs: Vec<PathBuf> = selected_paths
            .iter()
            .filter(|p| p.is_dir())
            .cloned()
            .collect();
        if !selected_dirs.is_empty() && ui.button(t.ctx_calc_selected_size).clicked() {
            actions.push(AppAction::CalculateDirSizes(selected_dirs));
            ui.close_menu();
        }

        ui.menu_button(t.tag_menu, |ui| {
            for (idx, color) in TagColor::ALL.iter().enumerate() {
                let (r, g, b) = color.rgb();
                let label = egui::RichText::new(format!("●  {}", t.tag_names[idx]))
                    .color(egui::Color32::from_rgb(r, g, b));
                if ui.button(label).clicked() {
                    actions.push(AppAction::SetTag {
                        paths: selected_paths.to_vec(),
                        color: Some(*color),
                    });
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui.button(t.tag_clear).clicked() {
                actions.push(AppAction::SetTag {
                    paths: selected_paths.to_vec(),
                    color: None,
                });
                ui.close_menu();
            }
        });

        ui.separator();

        if ui.button(t.ctx_copy_path).clicked() {
            actions.push(AppAction::CopyPathsText(selected_paths.to_vec()));
            ui.close_menu();
        }
        if ui.button(t.ctx_copy_name).clicked() {
            actions.push(AppAction::CopyNamesText(selected_paths.to_vec()));
            ui.close_menu();
        }

        ui.separator();

        if ui.button(t.ctx_open_powershell).clicked() {
            let term_dir = if single_is_dir {
                item.to_path_buf()
            } else {
                current_dir.to_path_buf()
            };
            actions.push(AppAction::OpenPowerShell(term_dir));
            ui.close_menu();
        }
        if ui.button(t.ctx_open_cmd).clicked() {
            let term_dir = if single_is_dir {
                item.to_path_buf()
            } else {
                current_dir.to_path_buf()
            };
            actions.push(AppAction::OpenCmd(term_dir));
            ui.close_menu();
        }
        if ui.button(t.ctx_reveal_explorer).clicked() {
            actions.push(AppAction::RevealInExplorer(item.to_path_buf()));
            ui.close_menu();
        }
        if ui.button(t.ctx_properties).clicked() {
            actions.push(AppAction::ShowProperties(item.to_path_buf()));
            ui.close_menu();
        }

        ui.separator();

        if ui.button(t.ctx_recycle).clicked() {
            actions.push(AppAction::DeleteToRecycleBin(pane));
            ui.close_menu();
        }
        if ui
            .button(
                egui::RichText::new(t.ctx_fast_delete)
                    .color(egui::Color32::from_rgb(242, 106, 106)),
            )
            .clicked()
        {
            actions.push(AppAction::RequestFastDelete(pane));
            ui.close_menu();
        }
    } else {
        if ui
            .add_enabled(has_clip_files, egui::Button::new(t.ctx_paste))
            .clicked()
        {
            actions.push(AppAction::PasteInto(pane));
            ui.close_menu();
        }
        ui.menu_button(t.view_menu, |ui| {
            let items = [
                (ViewMode::Details, t.view_details, "Ctrl+1"),
                (ViewMode::CompactList, t.view_list, "Ctrl+2"),
                (ViewMode::MediumThumbs, t.view_medium, "Ctrl+3"),
                (ViewMode::LargeThumbs, t.view_large, "Ctrl+4"),
            ];
            for (mode, label, sc) in items {
                let prefix = if view_mode == mode { "● " } else { "   " };
                if ui.button(format!("{}{}  ({})", prefix, label, sc)).clicked() {
                    actions.push(AppAction::SetViewMode(mode));
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        if ui.button(t.ctx_new_folder).clicked() {
            actions.push(AppAction::OpenNewItemModal {
                pane,
                is_dir: true,
            });
            ui.close_menu();
        }
        if ui.button(t.ctx_new_file).clicked() {
            actions.push(AppAction::OpenNewItemModal {
                pane,
                is_dir: false,
            });
            ui.close_menu();
        }
        ui.separator();
        if ui.button(t.ctx_calc_all_sizes).clicked() {
            actions.push(AppAction::CalculateAllDirSizes(pane));
            ui.close_menu();
        }
        if ui.button(t.ctx_search_here).clicked() {
            actions.push(AppAction::OpenSearchPanel(Some(current_dir.to_path_buf())));
            ui.close_menu();
        }
        if ui.button(t.dedup_title).clicked() {
            actions.push(AppAction::OpenDedupModal(current_dir.to_path_buf()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button(t.ctx_open_powershell).clicked() {
            actions.push(AppAction::OpenPowerShell(current_dir.to_path_buf()));
            ui.close_menu();
        }
        if ui.button(t.ctx_open_cmd).clicked() {
            actions.push(AppAction::OpenCmd(current_dir.to_path_buf()));
            ui.close_menu();
        }
        if ui.button(t.ctx_copy_cur_dir).clicked() {
            actions.push(AppAction::CopyPathsText(vec![current_dir.to_path_buf()]));
            ui.close_menu();
        }
        if ui.button(t.ctx_pin_favorite).clicked() {
            actions.push(AppAction::PinFavorite(current_dir.to_path_buf()));
            ui.close_menu();
        }
        if ui.button(t.ctx_refresh).clicked() {
            actions.push(AppAction::Refresh(pane));
            ui.close_menu();
        }
    }
}
