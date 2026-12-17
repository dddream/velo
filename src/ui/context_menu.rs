use crate::i18n::Strings;
use crate::model::{PaneId, TagColor, ViewMode};
use crate::ui::AppAction;
use crate::win::external_tools::{
    archive_extract_stem, is_convertible_image_path, is_convertible_video_path, is_extractable_path,
};
use eframe::egui;
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_arguments)]
pub fn show_file_context_menu(
    ui: &mut egui::Ui,
    t: &Strings,
    pane: PaneId,
    current_dir: &Path,
    selected_items: &[(PathBuf, bool)],
    single_is_dir: bool,
    clicked_item: Option<&Path>,
    dual_pane: bool,
    has_clip_files: bool,
    has_7zip: bool,
    view_mode: ViewMode,
    actions: &mut Vec<AppAction>,
) {
    ui.set_min_width(210.0);

    if let Some(item) = clicked_item {
        let selected_paths =
            || -> Vec<PathBuf> { selected_items.iter().map(|(p, _)| p.clone()).collect() };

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
            if ui.button(t.treemap).clicked() {
                actions.push(AppAction::OpenTreemap(item.to_path_buf()));
                ui.close_menu();
            }
        } else if selected_items.len() == 1 {
            if ui.button(t.ctx_open_default).clicked() {
                actions.push(AppAction::OpenPath(item.to_path_buf()));
                ui.close_menu();
            }
            if ui.button(t.ctx_open_with).clicked() {
                actions.push(AppAction::OpenWith(item.to_path_buf()));
                ui.close_menu();
            }
            if super::can_browse_archive(item) {
                if ui.button(t.browse_zip).clicked() {
                    actions.push(AppAction::BrowseZip(item.to_owned()));
                    ui.close_menu();
                }
            } else if ui.button(t.ctx_quick_look).clicked() {
                actions.push(AppAction::OpenQuickLook(pane));
                ui.close_menu();
            }
            let ext_low = item
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext_low.as_str(), "exe" | "msi" | "bat" | "cmd" | "ps1")
                && ui.button(t.ctx_run_as_admin).clicked()
            {
                actions.push(AppAction::RunAsAdmin(item.to_path_buf()));
                ui.close_menu();
            }
        }

        // Single zero-syscall classification pass using cached `is_dir` flags from `FileEntry`
        let mut extractable = Vec::new();
        let mut images = Vec::new();
        let mut videos = Vec::new();
        let mut selected_dirs = Vec::new();
        for (p, is_dir) in selected_items {
            if *is_dir {
                selected_dirs.push(p.clone());
            } else {
                if is_extractable_path(p, has_7zip) {
                    extractable.push(p.clone());
                }
                if is_convertible_image_path(p) {
                    images.push(p.clone());
                } else if is_convertible_video_path(p) {
                    videos.push(p.clone());
                }
            }
        }

        // Archive extraction (supports multi-select; auto-uses installed 7-Zip for .zip/.7z/.rar/.tar/.iso etc., falls back to built-in Rust ZIP)
        if !extractable.is_empty() {
            ui.separator();
            let here_lbl = if has_7zip {
                t.ctx_extract_7z_here
            } else {
                t.ctx_extract_here
            };
            let folder_lbl = if extractable.len() == 1 {
                let stem = archive_extract_stem(&extractable[0]);
                if has_7zip {
                    format!(r#"{} "{}\""#, t.ctx_extract_7z_folder, stem)
                } else {
                    format!(r#"{} "{}\""#, t.ctx_extract_folder, stem)
                }
            } else if has_7zip {
                format!("{} ({})", t.ctx_extract_7z_folder, extractable.len())
            } else {
                format!("{} ({})", t.ctx_extract_folder, extractable.len())
            };

            if ui.button(here_lbl).clicked() {
                actions.push(AppAction::ExtractArchives {
                    archives: extractable.clone(),
                    dest_dir: current_dir.to_path_buf(),
                    into_subdir: false,
                    use_7zip: has_7zip,
                });
                ui.close_menu();
            }
            if ui.button(folder_lbl).clicked() {
                actions.push(AppAction::ExtractArchives {
                    archives: extractable,
                    dest_dir: current_dir.to_path_buf(),
                    into_subdir: true,
                    use_7zip: has_7zip,
                });
                ui.close_menu();
            }
        }

        // Media convert / resize actions (Images: built-in pure Rust + WIC; Videos: auto-detected FFmpeg)
        if !images.is_empty() || !videos.is_empty() {
            ui.separator();
            if !images.is_empty() {
                let lbl = if images.len() > 1 {
                    format!("{} ({})", t.ctx_convert_image, images.len())
                } else {
                    t.ctx_convert_image.to_string()
                };
                if ui.button(lbl).clicked() {
                    actions.push(AppAction::OpenImageConvertModal {
                        paths: images,
                        dest_dir: current_dir.to_path_buf(),
                    });
                    ui.close_menu();
                }
            }
            if !videos.is_empty() {
                let lbl = if videos.len() > 1 {
                    format!("{} ({})", t.ctx_convert_video, videos.len())
                } else {
                    t.ctx_convert_video.to_string()
                };
                if ui.button(lbl).clicked() {
                    actions.push(AppAction::OpenVideoConvertModal {
                        paths: videos,
                        dest_dir: current_dir.to_path_buf(),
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
            actions.push(AppAction::AddToShelf(selected_paths()));
            ui.close_menu();
        }
        if has_7zip {
            ui.menu_button(t.ctx_7zip_menu, |ui| {
                if ui.button(t.ctx_7z_compress_7z).clicked() {
                    actions.push(AppAction::CompressWith7Zip {
                        pane,
                        paths: selected_paths(),
                        as_7z: true,
                    });
                    ui.close_menu();
                }
                if ui.button(t.ctx_7z_compress_zip).clicked() {
                    actions.push(AppAction::CompressWith7Zip {
                        pane,
                        paths: selected_paths(),
                        as_7z: false,
                    });
                    ui.close_menu();
                }
            });
        } else if ui.button(t.ctx_compress_zip).clicked() {
            actions.push(AppAction::CompressToZip {
                pane,
                paths: selected_paths(),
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

        if selected_items.len() == 1 && ui.button(t.ctx_rename).clicked() {
            actions.push(AppAction::StartInlineRename(pane));
            ui.close_menu();
        }
        let batch_label = if selected_items.len() > 1 {
            format!("{} ({})", t.ctx_batch_rename, selected_items.len())
        } else {
            t.ctx_batch_rename.to_string()
        };
        if ui.button(batch_label).clicked() {
            actions.push(AppAction::OpenBatchRename(pane));
            ui.close_menu();
        }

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
                        paths: selected_paths(),
                        color: Some(*color),
                    });
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui.button(t.tag_clear).clicked() {
                actions.push(AppAction::SetTag {
                    paths: selected_paths(),
                    color: None,
                });
                ui.close_menu();
            }
        });

        ui.separator();

        if ui.button(t.ctx_copy_path).clicked() {
            actions.push(AppAction::CopyPathsText(selected_paths()));
            ui.close_menu();
        }
        if ui.button(t.ctx_copy_name).clicked() {
            actions.push(AppAction::CopyNamesText(selected_paths()));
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
                (ViewMode::Photos, t.view_photos, "Ctrl+5"),
            ];
            for (mode, label, sc) in items {
                let prefix = if view_mode == mode { "● " } else { "   " };
                if ui
                    .button(format!("{}{}  ({})", prefix, label, sc))
                    .clicked()
                {
                    actions.push(AppAction::SetViewMode(mode));
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        if ui.button(t.ctx_new_folder).clicked() {
            actions.push(AppAction::OpenNewItemModal { pane, is_dir: true });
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
