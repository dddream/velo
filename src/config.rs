use crate::i18n::Language;
use crate::model::{PaneId, SortSpec, TagColor, ViewMode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GlobalHotkeyPreset {
    #[default]
    AltShiftE,
    CtrlAltE,
    CtrlShiftE,
    AltGrave,
    Disabled,
}

impl GlobalHotkeyPreset {
    pub const ALL: [GlobalHotkeyPreset; 5] = [
        GlobalHotkeyPreset::AltShiftE,
        GlobalHotkeyPreset::CtrlAltE,
        GlobalHotkeyPreset::CtrlShiftE,
        GlobalHotkeyPreset::AltGrave,
        GlobalHotkeyPreset::Disabled,
    ];

    pub fn shortcut_label(self) -> Option<&'static str> {
        match self {
            Self::AltShiftE => Some("Alt+Shift+E"),
            Self::CtrlAltE => Some("Ctrl+Alt+E"),
            Self::CtrlShiftE => Some("Ctrl+Shift+E"),
            Self::AltGrave => Some("Alt+`"),
            Self::Disabled => None,
        }
    }

    /// Returns `(win32_modifiers, win32_vk)` for `RegisterHotKey`.
    pub fn win32_binding(self) -> Option<(u32, u32)> {
        const MOD_ALT: u32 = 0x0001;
        const MOD_CONTROL: u32 = 0x0002;
        const MOD_SHIFT: u32 = 0x0004;
        const MOD_NOREPEAT: u32 = 0x4000;
        const VK_E: u32 = 0x45;
        const VK_OEM_3: u32 = 0xC0;

        match self {
            Self::AltShiftE => Some((MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, VK_E)),
            Self::CtrlAltE => Some((MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_E)),
            Self::CtrlShiftE => Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_E)),
            Self::AltGrave => Some((MOD_ALT | MOD_NOREPEAT, VK_OEM_3)),
            Self::Disabled => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    #[serde(alias = "Dark")]
    VeloDark,
    CatppuccinMocha,
    TokyoNight,
    Nord,
    OneDark,
    #[serde(alias = "Light")]
    CleanLight,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 6] = [
        ThemeMode::VeloDark,
        ThemeMode::CatppuccinMocha,
        ThemeMode::TokyoNight,
        ThemeMode::Nord,
        ThemeMode::OneDark,
        ThemeMode::CleanLight,
    ];

    pub fn is_dark(self) -> bool {
        !matches!(self, ThemeMode::CleanLight)
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ThemeMode::VeloDark => "Velo Dark",
            ThemeMode::CatppuccinMocha => "Catppuccin Mocha",
            ThemeMode::TokyoNight => "Tokyo Night",
            ThemeMode::Nord => "Nord",
            ThemeMode::OneDark => "One Dark",
            ThemeMode::CleanLight => "Clean Light",
        }
    }

    pub fn toggle_light_dark(self) -> Self {
        if self.is_dark() {
            ThemeMode::CleanLight
        } else {
            ThemeMode::VeloDark
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoriteItem {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub path: String,
    #[serde(default)]
    pub sort: SortSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

pub const MAX_WORKSPACES: usize = 32;
pub const MAX_WORKSPACE_NAME: usize = 64;
pub const MAX_WORKSPACE_TABS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceError {
    EmptyName,
    InvalidName,
    DuplicateName,
    Full,
    TooManyTabs,
    InvalidLayout,
    Missing,
}

/// A workspace saves the tab layout only. Preferences, history and tags stay global.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedWorkspace {
    pub name: String,
    pub left_tabs: Vec<SavedTab>,
    pub left_active_tab: usize,
    pub right_tabs: Vec<SavedTab>,
    pub right_active_tab: usize,
    pub dual_pane: bool,
    pub active_pane: PaneId,
}

impl NamedWorkspace {
    pub fn capture(name: impl Into<String>, config: &AppConfig) -> Self {
        Self {
            name: name.into(),
            left_tabs: config.left_tabs.clone(),
            left_active_tab: config.left_active_tab,
            right_tabs: config.right_tabs.clone(),
            right_active_tab: config.right_active_tab,
            dual_pane: config.dual_pane,
            active_pane: config.active_pane,
        }
    }

    fn validate(&mut self) -> Result<(), WorkspaceError> {
        // Do not probe paths here. Saved tabs can be on disconnected shares.
        for tabs in [&self.left_tabs, &self.right_tabs] {
            if tabs.len() > MAX_WORKSPACE_TABS {
                return Err(WorkspaceError::TooManyTabs);
            }
            if tabs.is_empty()
                || tabs
                    .iter()
                    .any(|t| t.path.trim().is_empty() || t.path.contains('\0'))
            {
                return Err(WorkspaceError::InvalidLayout);
            }
        }
        self.left_active_tab = self.left_active_tab.min(self.left_tabs.len() - 1);
        self.right_active_tab = self.right_active_tab.min(self.right_tabs.len() - 1);
        if !self.dual_pane {
            self.active_pane = PaneId::Left;
        }
        Ok(())
    }
}

fn workspace_name(
    name: &str,
    saved: &[NamedWorkspace],
    editing: Option<usize>,
) -> Result<String, WorkspaceError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(WorkspaceError::EmptyName);
    }
    if name.chars().count() > MAX_WORKSPACE_NAME || name.chars().any(char::is_control) {
        return Err(WorkspaceError::InvalidName);
    }
    let key = name.to_lowercase();
    if saved
        .iter()
        .enumerate()
        .any(|(i, w)| Some(i) != editing && w.name.to_lowercase() == key)
    {
        return Err(WorkspaceError::DuplicateName);
    }
    Ok(name.to_owned())
}

// Ignore a malformed optional workspace without discarding the user's main configuration.
fn read_workspaces<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<NamedWorkspace>, D::Error> {
    let mut saved = Vec::new();
    if let toml::Value::Array(entries) = toml::Value::deserialize(deserializer)? {
        for value in entries {
            if saved.len() == MAX_WORKSPACES {
                break;
            }
            let Ok(mut workspace) = value.try_into::<NamedWorkspace>() else {
                continue;
            };
            let Ok(name) = workspace_name(&workspace.name, &saved, None) else {
                continue;
            };
            workspace.name = name;
            if workspace.validate().is_ok() {
                saved.push(workspace);
            }
        }
    }
    Ok(saved)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrecencyEntry {
    pub path: String,
    pub visits: u32,
    pub last_unix: u64,
}

impl FrecencyEntry {
    /// Zoxide-inspired frecency score combining frequency and recency decay.
    pub fn score(&self, now_unix: u64) -> f64 {
        let age_hours = now_unix.saturating_sub(self.last_unix) as f64 / 3600.0;
        let recency_weight = if age_hours < 1.0 {
            4.0
        } else if age_hours < 24.0 {
            2.5
        } else if age_hours < 24.0 * 7.0 {
            1.4
        } else if age_hours < 24.0 * 30.0 {
            0.8
        } else {
            0.35
        };
        (self.visits as f64).max(1.0) * recency_weight
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub language: Language,
    pub theme: ThemeMode,
    pub view_mode: ViewMode,
    pub global_hotkey: GlobalHotkeyPreset,
    pub show_hidden: bool,
    pub dirs_first: bool,
    pub dual_pane: bool,
    pub inspector_open: bool,
    pub thumbnail_disk_cache: bool,
    pub active_pane: PaneId,
    pub window_size: [f32; 2],
    pub sidebar_width: f32,
    pub favorites: Vec<FavoriteItem>,
    pub left_tabs: Vec<SavedTab>,
    pub left_active_tab: usize,
    pub right_tabs: Vec<SavedTab>,
    pub right_active_tab: usize,
    #[serde(
        default,
        deserialize_with = "read_workspaces",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub workspaces: Vec<NamedWorkspace>,
    pub recent_paths: Vec<String>,
    pub frecency: Vec<FrecencyEntry>,
    /// Keyed by lowercased absolute path string -> TagColor
    pub tags: HashMap<String, TagColor>,
    /// Per-folder remembered ViewMode (lowercased dir path -> ViewMode)
    pub folder_views: HashMap<String, ViewMode>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = default_home_dir();
        let home_str = home.to_string_lossy().into_owned();
        let mut favorites = Vec::new();
        for (label, sub) in [
            ("桌面", "Desktop"),
            ("下載", "Downloads"),
            ("文件", "Documents"),
            ("圖片", "Pictures"),
        ] {
            let p = home.join(sub);
            if p.exists() {
                favorites.push(FavoriteItem {
                    name: label.to_string(),
                    path: p.to_string_lossy().into_owned(),
                });
            }
        }
        if favorites.is_empty() {
            favorites.push(FavoriteItem {
                name: "C:".to_string(),
                path: r"C:\".to_string(),
            });
        }

        Self {
            language: Language::ZhTw,
            theme: ThemeMode::VeloDark,
            view_mode: ViewMode::Details,
            global_hotkey: GlobalHotkeyPreset::AltShiftE,
            show_hidden: false,
            dirs_first: true,
            dual_pane: false,
            inspector_open: false,
            thumbnail_disk_cache: false,
            active_pane: PaneId::Left,
            window_size: [1340.0, 840.0],
            sidebar_width: 224.0,
            favorites,
            left_tabs: vec![SavedTab {
                path: home_str.clone(),
                sort: SortSpec::default(),
                custom_title: None,
                pinned: false,
            }],
            left_active_tab: 0,
            right_tabs: vec![SavedTab {
                path: r"C:\".to_string(),
                sort: SortSpec::default(),
                custom_title: None,
                pinned: false,
            }],
            right_active_tab: 0,
            workspaces: Vec::new(),
            recent_paths: vec![home_str],
            frecency: Vec::new(),
            tags: HashMap::new(),
            folder_views: HashMap::new(),
        }
    }
}

pub fn default_home_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(r"C:\")
}

pub const CONFIG_FILE_NAME: &str = "velo.toml";

pub fn portable_config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join(CONFIG_FILE_NAME);
        }
    }
    PathBuf::from(CONFIG_FILE_NAME)
}

pub fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl AppConfig {
    pub fn save_workspace(&mut self, name: &str) -> Result<usize, WorkspaceError> {
        let name = workspace_name(name, &self.workspaces, None)?;
        let index = self.workspaces.len();
        if index >= MAX_WORKSPACES {
            return Err(WorkspaceError::Full);
        }
        let mut workspace = NamedWorkspace::capture(name, self);
        workspace.validate()?;
        self.workspaces.push(workspace);
        Ok(index)
    }

    pub fn rename_workspace(&mut self, index: usize, name: &str) -> Result<(), WorkspaceError> {
        let name = workspace_name(name, &self.workspaces, Some(index))?;
        self.workspaces
            .get_mut(index)
            .ok_or(WorkspaceError::Missing)?
            .name = name;
        Ok(())
    }

    pub fn update_workspace(&mut self, index: usize) -> Result<(), WorkspaceError> {
        let current = self.workspaces.get(index).ok_or(WorkspaceError::Missing)?;
        let mut replacement = NamedWorkspace::capture(&current.name, self);
        replacement.validate()?;
        self.workspaces[index] = replacement;
        Ok(())
    }

    pub fn delete_workspace(&mut self, index: usize) -> Result<(), WorkspaceError> {
        if index >= self.workspaces.len() {
            return Err(WorkspaceError::Missing);
        }
        self.workspaces.remove(index);
        Ok(())
    }

    pub fn load_portable() -> (Self, PathBuf) {
        let path = portable_config_path();
        let cfg = Self::load_from(&path);
        (cfg, path)
    }

    pub fn load_from(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(content) => match toml::from_str::<AppConfig>(&content) {
                Ok(mut cfg) => {
                    if !cfg.window_size[0].is_finite() {
                        cfg.window_size[0] = 1360.0;
                    }
                    if !cfg.window_size[1].is_finite() {
                        cfg.window_size[1] = 840.0;
                    }
                    if !cfg.sidebar_width.is_finite() {
                        cfg.sidebar_width = 224.0;
                    }
                    cfg
                }
                Err(_) => {
                    // Preserve unparseable user config before falling back to defaults so on_exit
                    // never silently destroys tags/favorites/tabs.
                    if !content.trim().is_empty() {
                        let bak = path.with_extension("toml.bak");
                        let _ = std::fs::copy(path, bak);
                    }
                    AppConfig::default()
                }
            },
            Err(_) => AppConfig::default(),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;
        let serialized = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let pid = std::process::id();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(CONFIG_FILE_NAME);
        let tmp_path = path.with_file_name(format!("{}.{}.tmp", file_name, pid));

        let write_res = (|| -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp_path)?;
            f.write_all(serialized.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e.to_string());
        }

        // On Windows, `std::fs::rename` uses `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`,
        // atomically replacing the destination without deleting it first.
        if let Err(e) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e.to_string());
        }
        Ok(())
    }

    pub fn push_recent(&mut self, path: &Path) {
        let s = path.to_string_lossy().into_owned();
        if s.is_empty() {
            return;
        }
        self.recent_paths.retain(|x| !x.eq_ignore_ascii_case(&s));
        self.recent_paths.insert(0, s.clone());
        if self.recent_paths.len() > 30 {
            self.recent_paths.truncate(30);
        }

        // Update frecency database
        let now = now_unix_secs();
        if let Some(entry) = self
            .frecency
            .iter_mut()
            .find(|e| e.path.eq_ignore_ascii_case(&s))
        {
            entry.visits = entry.visits.saturating_add(1);
            entry.last_unix = now;
        } else {
            self.frecency.push(FrecencyEntry {
                path: s,
                visits: 1,
                last_unix: now,
            });
            if self.frecency.len() > 120 {
                self.frecency
                    .sort_by(|a, b| b.score(now).total_cmp(&a.score(now)));
                self.frecency.truncate(100);
            }
        }
    }

    /// Returns frequent & recent paths ranked by zoxide-like frecency score.
    pub fn ranked_frecency_paths(&self, limit: usize) -> Vec<(String, u32)> {
        let now = now_unix_secs();
        let mut items: Vec<&FrecencyEntry> = self.frecency.iter().collect();
        items.sort_by(|a, b| b.score(now).total_cmp(&a.score(now)));
        let mut out: Vec<(String, u32)> = items
            .into_iter()
            .take(limit)
            .map(|e| (e.path.clone(), e.visits))
            .collect();
        // Backfill with recent_paths if frecency is still sparse
        for r in &self.recent_paths {
            if out.len() >= limit {
                break;
            }
            if !out.iter().any(|(p, _)| p.eq_ignore_ascii_case(r)) {
                out.push((r.clone(), 1));
            }
        }
        out
    }

    pub fn view_mode_for(&self, dir: &Path) -> ViewMode {
        let key = dir.to_string_lossy().to_lowercase();
        self.folder_views
            .get(&key)
            .copied()
            .unwrap_or(self.view_mode)
    }

    pub fn set_view_mode_for(&mut self, dir: &Path, mode: ViewMode) {
        let key = dir.to_string_lossy().to_lowercase();
        if self.folder_views.len() >= 240 && !self.folder_views.contains_key(&key) {
            if let Some(first_key) = self.folder_views.keys().next().cloned() {
                self.folder_views.remove(&first_key);
            }
        }
        self.folder_views.insert(key, mode);
    }

    pub fn get_tag(&self, path: &Path) -> Option<TagColor> {
        let key = path.to_string_lossy().to_lowercase();
        self.tags.get(&key).copied()
    }

    pub fn set_tag(&mut self, path: &Path, color: Option<TagColor>) {
        let key = path.to_string_lossy().to_lowercase();
        match color {
            Some(c) => {
                self.tags.insert(key, c);
            }
            None => {
                self.tags.remove(&key);
            }
        }
    }

    pub fn tag_counts(&self) -> [usize; 6] {
        let mut counts = [0usize; 6];
        for c in self.tags.values() {
            let idx = match c {
                TagColor::Red => 0,
                TagColor::Orange => 1,
                TagColor::Yellow => 2,
                TagColor::Green => 3,
                TagColor::Blue => 4,
                TagColor::Purple => 5,
            };
            counts[idx] += 1;
        }
        counts
    }

    pub fn paths_with_tag(&self, color: TagColor) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .tags
            .iter()
            .filter(|&(_, &v)| v == color)
            .map(|(k, _)| PathBuf::from(k))
            .collect();
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_tabs_default_to_unpinned_and_no_workspaces() {
        let cfg: AppConfig = toml::from_str("[[left_tabs]]\npath = 'C:\\old'\n").unwrap();
        assert_eq!(cfg.left_tabs[0].path, r"C:\old");
        assert!(!cfg.left_tabs[0].pinned);
        assert!(cfg.workspaces.is_empty());
    }

    #[test]
    fn workspace_roundtrip_preserves_both_panes_and_independent_tab_settings() {
        let mut cfg = AppConfig {
            dual_pane: true,
            active_pane: PaneId::Right,
            ..Default::default()
        };
        cfg.left_tabs[0].pinned = true;
        cfg.right_tabs.push(SavedTab {
            path: r"\\offline-nas\工作".into(),
            sort: SortSpec {
                column: crate::model::SortColumn::Size,
                order: crate::model::SortOrder::Desc,
                dirs_first: false,
            },
            custom_title: Some("照片".into()),
            pinned: true,
        });
        cfg.right_active_tab = 1;
        assert_eq!(cfg.save_workspace("  家庭相簿  "), Ok(0));
        let saved = cfg.workspaces[0].clone();
        assert_eq!(saved.name, "家庭相簿");
        cfg.right_tabs.clear();
        cfg.left_tabs[0].pinned = false;
        let loaded: AppConfig = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(loaded.workspaces, [saved]);
        assert!(loaded.workspaces[0].left_tabs[0].pinned);
        assert_eq!(loaded.workspaces[0].right_tabs.len(), 2);
        assert_eq!(loaded.workspaces[0].right_active_tab, 1);
        assert_eq!(loaded.workspaces[0].active_pane, PaneId::Right);
    }

    #[test]
    fn workspace_edits_are_validated_before_replacing_saved_layouts() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.save_workspace("  "), Err(WorkspaceError::EmptyName));
        assert_eq!(cfg.save_workspace("a\nb"), Err(WorkspaceError::InvalidName));
        assert_eq!(cfg.save_workspace("Équipe"), Ok(0));
        assert_eq!(
            cfg.save_workspace(" équipe "),
            Err(WorkspaceError::DuplicateName)
        );
        assert_eq!(cfg.save_workspace("Travel"), Ok(1));
        assert_eq!(
            cfg.rename_workspace(0, "travel"),
            Err(WorkspaceError::DuplicateName)
        );
        assert_eq!(cfg.workspaces[0].name, "Équipe");
        cfg.rename_workspace(0, "ÉQUIPE").unwrap();
        cfg.left_tabs[0].path = r"C:\team".into();
        cfg.update_workspace(0).unwrap();
        assert_eq!(cfg.workspaces[0].left_tabs[0].path, r"C:\team");
        assert_eq!(cfg.workspaces[0].name, "ÉQUIPE");
        let snapshot = cfg.workspaces[0].clone();
        cfg.left_tabs.clear();
        assert_eq!(cfg.update_workspace(0), Err(WorkspaceError::InvalidLayout));
        assert_eq!(cfg.workspaces[0], snapshot);
        assert_eq!(cfg.delete_workspace(2), Err(WorkspaceError::Missing));
        cfg.delete_workspace(0).unwrap();
        assert_eq!(cfg.workspaces.len(), 1);
        assert_eq!(cfg.workspaces[0].name, "Travel");
    }

    #[test]
    fn workspace_limits_dont_truncate_or_evict_existing_layouts() {
        let mut cfg = AppConfig::default();
        assert_eq!(
            cfg.save_workspace(&"家".repeat(MAX_WORKSPACE_NAME + 1)),
            Err(WorkspaceError::InvalidName)
        );
        assert_eq!(cfg.save_workspace(&"家".repeat(MAX_WORKSPACE_NAME)), Ok(0));
        for n in 1..MAX_WORKSPACES {
            cfg.save_workspace(&n.to_string()).unwrap();
        }
        assert_eq!(cfg.save_workspace("extra"), Err(WorkspaceError::Full));
        let existing = cfg.workspaces.clone();
        cfg.left_tabs = vec![cfg.left_tabs[0].clone(); MAX_WORKSPACE_TABS + 1];
        assert_eq!(cfg.update_workspace(0), Err(WorkspaceError::TooManyTabs));
        assert_eq!(cfg.workspaces, existing);
    }

    #[test]
    fn malformed_workspace_does_not_reset_the_rest_of_the_config() {
        let mut cfg = AppConfig {
            language: Language::Ja,
            ..Default::default()
        };
        cfg.save_workspace("Home").unwrap();
        cfg.workspaces[0].left_active_tab = 99;
        cfg.workspaces[0].active_pane = PaneId::Right;
        cfg.workspaces.push(cfg.workspaces[0].clone());
        let mut raw = toml::to_string_pretty(&cfg).unwrap();
        raw.push_str("\n[[workspaces]]\nname = 'broken'\nleft_tabs = 'oops'\n");
        let loaded: AppConfig = toml::from_str(&raw).unwrap();
        assert_eq!(loaded.language, Language::Ja);
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.workspaces[0].left_active_tab, 0);
        assert_eq!(loaded.workspaces[0].active_pane, PaneId::Left);
    }

    #[test]
    fn test_config_roundtrip() {
        let dir = std::env::temp_dir().join("velo_test_cfg_v2");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(CONFIG_FILE_NAME);

        let mut cfg = AppConfig {
            dual_pane: true,
            show_hidden: true,
            theme: ThemeMode::CatppuccinMocha,
            language: Language::En,
            ..Default::default()
        };
        cfg.push_recent(Path::new(r"C:\Windows"));
        cfg.push_recent(Path::new(r"C:\Windows"));
        cfg.set_tag(Path::new(r"C:\Windows\notepad.exe"), Some(TagColor::Blue));

        cfg.save_to(&path).expect("save config");
        let loaded = AppConfig::load_from(&path);

        assert!(loaded.dual_pane);
        assert!(loaded.show_hidden);
        assert_eq!(loaded.theme, ThemeMode::CatppuccinMocha);
        assert_eq!(loaded.language, Language::En);
        assert_eq!(
            loaded.get_tag(Path::new(r"C:\Windows\notepad.exe")),
            Some(TagColor::Blue)
        );
        let ranked = loaded.ranked_frecency_paths(5);
        assert_eq!(ranked[0].0, r"C:\Windows");
        assert_eq!(ranked[0].1, 2);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_corrupt_config_falls_back_safely() {
        let dir = std::env::temp_dir().join("velo_test_corrupt_v2");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("bad.toml");
        std::fs::write(&path, "not valid {{{ toml = [").unwrap();
        let loaded = AppConfig::load_from(&path);
        assert!(!loaded.left_tabs.is_empty());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_portable_config_path_uses_velo_toml() {
        let p = portable_config_path();
        assert_eq!(p.file_name().and_then(|n| n.to_str()), Some("velo.toml"));
    }
}
