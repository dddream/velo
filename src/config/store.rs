use super::{AppConfig, MAX_WORKSPACES};
use crate::fs::staged_output::StagedOutput;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml::{Table, Value};
use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_FLAG_OPEN_REPARSE_POINT,
};

/// Each window compares against its own last successful save. Keeping this
/// separate from the merged file prevents the next save from undoing a peer's edits.
pub struct ConfigStore {
    path: PathBuf,
    local: AppConfig,
}

impl ConfigStore {
    pub(super) fn open(path: PathBuf) -> (AppConfig, Self) {
        let local = AppConfig::load_from(&path);
        (local.clone(), Self { path, local })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&mut self, config: &AppConfig) -> Result<(), String> {
        let before = Table::try_from(&self.local).map_err(|e| e.to_string())?;
        let now = Table::try_from(config).map_err(|e| e.to_string())?;
        if before == now {
            return Ok(());
        }

        let _lock = lock(&self.path).map_err(|e| e.to_string())?;
        let merged = match fs::read_to_string(&self.path) {
            Ok(raw) => {
                // Never write default settings over invalid or incompatible data.
                let mut latest = toml::from_str::<Table>(&raw).map_err(|e| e.to_string())?;
                let loaded = toml::from_str::<AppConfig>(&raw).map_err(|e| e.to_string())?;
                if self.local.recent_paths != config.recent_paths {
                    let paths = merge_recent(
                        &self.local.recent_paths,
                        &config.recent_paths,
                        loaded.recent_paths,
                    );
                    latest.insert(
                        "recent_paths".into(),
                        Value::try_from(paths).map_err(|e| e.to_string())?,
                    );
                }
                if !latest.contains_key("favorites") && before["favorites"] != now["favorites"] {
                    latest.insert(
                        "favorites".into(),
                        Value::try_from(loaded.favorites).map_err(|e| e.to_string())?,
                    );
                }
                merge(&mut latest, &before, &now)?;
                latest
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => now,
            Err(err) => return Err(err.to_string()),
        };
        let serialized = toml::to_string_pretty(&merged).map_err(|e| e.to_string())?;
        let (stage, mut file) = StagedOutput::create(&self.path)?;
        file.write_all(serialized.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        drop(file);
        stage
            .publish_replace(&self.path)
            .map_err(|e| e.to_string())?;
        self.local = config.clone();
        Ok(())
    }
}

// Lock a stable sidecar, since publishing replaces the TOML file handle.
// The OS releases the exclusive handle even if the writer crashes. An old
// empty lock file is harmless. Bound contention on the UI thread.
fn lock(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .attributes(FILE_ATTRIBUTE_HIDDEN)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let sidecar = path.with_extension("toml.lock");
    let mut retries = 8;
    loop {
        match options.open(&sidecar) {
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) && retries != 0 => {
                retries -= 1;
                std::thread::sleep(Duration::from_millis(4));
            }
            result => return result,
        }
    }
}

fn merge(latest: &mut Table, before: &Table, now: &Table) -> Result<(), String> {
    // The tab index and its list form one value. Treat a pane-mode change
    // and its active pane the same way, even if one member was unchanged.
    let pairs = [
        ("left_tabs", "left_active_tab"),
        ("right_tabs", "right_active_tab"),
        ("dual_pane", "active_pane"),
    ];
    for (key, value) in now {
        if before.get(key) == Some(value)
            && !pairs.iter().any(|&(a, b)| {
                (key == a || key == b) && (before[a] != now[a] || before[b] != now[b])
            })
        {
            continue;
        }
        match key.as_str() {
            "tags" | "folder_views" => {
                let dest = latest
                    .entry(key.clone())
                    .or_insert_with(|| Value::Table(Table::new()));
                let old = before[key].as_table().unwrap();
                let new = value.as_table().unwrap();
                let dest = dest.as_table_mut().ok_or_else(|| key.clone())?;
                for name in old.keys().filter(|name| !new.contains_key(name.as_str())) {
                    dest.remove(name);
                }
                for (name, val) in new {
                    if old.get(name) != Some(val) {
                        dest.insert(name.clone(), val.clone());
                    }
                }
            }
            "favorites" | "frecency" => merge_items(latest, before, now, key, "path")?,
            "recent_paths" => {} // Replayed in save().
            "workspaces" => {}   // Empty workspaces are omitted by serde.
            _ => {
                latest.insert(key.clone(), value.clone());
            }
        }
    }
    if before.get("workspaces") != now.get("workspaces") {
        merge_items(latest, before, now, "workspaces", "name")?;
    }
    Ok(())
}

// Replay just the new front of the MRU list. Its remaining entries are
// an ordered subsequence of this window's older history.
fn merge_recent(before: &[String], now: &[String], mut latest: Vec<String>) -> Vec<String> {
    let mut old = before.iter().rev();
    let unchanged = now
        .iter()
        .rev()
        .take_while(|p| old.any(|prev| prev == *p))
        .count();
    for path in now[..now.len() - unchanged].iter().rev() {
        latest.retain(|p| !p.eq_ignore_ascii_case(path));
        latest.insert(0, path.clone());
    }
    latest.truncate(30);
    latest
}

// Update named records independently. A deletion removes only the records
// present in this window's previous snapshot, never additions by another window.
fn merge_items(
    latest: &mut Table,
    before: &Table,
    now: &Table,
    key: &str,
    id: &str,
) -> Result<(), String> {
    fn items<'a>(table: &'a Table, key: &str) -> &'a [Value] {
        table
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    let name = |item: &Value| item.get(id).and_then(Value::as_str).map(str::to_lowercase);
    let old = items(before, key);
    let new = items(now, key);
    let old: HashMap<_, _> = old.iter().map(|v| (name(v), v)).collect();
    let retained: HashSet<_> = new.iter().map(name).collect();
    let dest = latest
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    let dest = dest.as_array_mut().ok_or_else(|| key.to_owned())?;
    dest.retain(|v| {
        let k = name(v);
        !old.contains_key(&k) || retained.contains(&k)
    });
    let mut positions: HashMap<_, _> = dest.iter().enumerate().map(|(i, v)| (name(v), i)).collect();
    for v in new {
        let k = name(v);
        if old.get(&k) == Some(&v) {
            continue;
        }
        if let Some(&i) = positions.get(&k) {
            dest[i] = v.clone();
        } else {
            positions.insert(k, dest.len());
            dest.push(v.clone());
        }
    }
    if key == "workspaces" && dest.len() > MAX_WORKSPACES {
        return Err(format!("{key} > {MAX_WORKSPACES}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TagColor;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let id = (u128::from(std::process::id()) << 64)
                | u128::from(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let dir = std::env::temp_dir().join(format!("velo-config-{id}"));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> PathBuf {
            self.0.join("velo.toml")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn shortcuts_survive_upgrade_restart_and_stale_window_saves() {
        let d = TestDir::new();
        let (mut fresh, mut store) = ConfigStore::open(d.path());
        assert!(!fresh.classic_shortcuts);
        fresh.show_hidden = !fresh.show_hidden;
        store.save(&fresh).unwrap();
        assert!(!AppConfig::load_from(&d.path()).classic_shortcuts);

        fs::write(d.path(), "show_hidden = true\nfuture = 42\n").unwrap();
        let (mut old, mut first) = ConfigStore::open(d.path());
        let (mut other, mut second) = ConfigStore::open(d.path());
        assert!(old.classic_shortcuts);
        old.classic_shortcuts = false;
        first.save(&old).unwrap();
        other.show_hidden = false;
        second.save(&other).unwrap();
        let (mut current, mut store) = ConfigStore::open(d.path());
        assert!(!current.classic_shortcuts && !current.show_hidden);
        current.classic_shortcuts = true;
        store.save(&current).unwrap();
        assert!(AppConfig::load_from(&d.path()).classic_shortcuts);
        assert!(fs::read_to_string(d.path())
            .unwrap()
            .contains("future = 42"));
    }

    #[test]
    fn stale_window_merges_preferences_metadata_and_unknown_fields() {
        let d = TestDir::new();
        fs::write(d.path(), "future = 77\n[future_table]\nname = 'test'\n").unwrap();
        let (mut a, mut first) = ConfigStore::open(d.path());
        let (mut b, mut second) = ConfigStore::open(d.path());
        a.close_to_tray = false;
        a.push_recent(Path::new("A"));
        a.set_tag(Path::new("A"), Some(TagColor::Red));
        a.save_workspace("A").unwrap();
        first.save(&a).unwrap();
        second.save(&b).unwrap(); // An untouched --new-window exits.
        b.show_hidden = true;
        b.push_recent(Path::new("B"));
        b.set_tag(Path::new("B"), Some(TagColor::Blue));
        b.save_workspace("B").unwrap();
        second.save(&b).unwrap();
        first.save(&a).unwrap();
        let loaded = AppConfig::load_from(&d.path());
        assert!(!loaded.close_to_tray);
        assert!(loaded.show_hidden);
        assert_eq!(loaded.tags.len(), 2);
        assert_eq!(&loaded.recent_paths[..2], ["B", "A"]);
        assert_eq!(loaded.frecency.len(), 2);
        assert_eq!(loaded.workspaces.len(), 2);
        a.delete_workspace(0).unwrap();
        a.set_tag(Path::new("A"), None);
        first.save(&a).unwrap();
        let loaded = AppConfig::load_from(&d.path());
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.workspaces[0].name, "B");
        assert_eq!(loaded.tags.len(), 1);
        assert_eq!(loaded.get_tag(Path::new("B")), Some(TagColor::Blue));
        let raw = fs::read_to_string(d.path()).unwrap();
        let table: Table = toml::from_str(&raw).unwrap();
        assert_eq!(table["future"].as_integer(), Some(77));
        assert_eq!(table["future_table"]["name"].as_str(), Some("test"));
    }

    #[test]
    fn missing_favorites_use_the_same_defaults_for_read_and_merge() {
        let d = TestDir::new();
        fs::write(d.path(), "close_to_tray = true").unwrap();
        let (mut a, mut store) = ConfigStore::open(d.path());
        let held = lock(&d.path()).unwrap();
        store.save(&a).unwrap(); // No changes, no write permissions required.
        drop(held);
        let n = a.favorites.len();
        a.favorites.push(crate::config::FavoriteItem {
            name: "new".into(),
            path: r"C:\new".into(),
        });
        store.save(&a).unwrap();
        let loaded = AppConfig::load_from(&d.path());
        assert_eq!(loaded.favorites.len(), n + 1);
        assert_eq!(loaded.favorites[n].name, "new");
    }

    #[test]
    fn changing_tabs_and_the_active_index_is_atomic_per_pane() {
        let d = TestDir::new();
        let (mut a, mut first) = ConfigStore::open(d.path());
        let (mut b, mut second) = ConfigStore::open(d.path());
        a.left_tabs.push(a.left_tabs[0].clone());
        a.left_active_tab = 1;
        a.right_tabs[0].pinned = true;
        first.save(&a).unwrap();
        b.left_tabs[0].pinned = true;
        second.save(&b).unwrap();
        let loaded = AppConfig::load_from(&d.path());
        assert_eq!(loaded.left_tabs.len(), 1);
        assert_eq!(loaded.left_active_tab, 0);
        assert!(loaded.left_tabs[0].pinned && loaded.right_tabs[0].pinned);
    }

    #[test]
    fn invalid_input_and_failed_io_keep_the_pending_edit_for_retry() {
        let d = TestDir::new();
        let (mut a, mut store) = ConfigStore::open(d.path());
        a.show_hidden = true;
        for bad in ["invalid @", "close_to_tray = 12"] {
            fs::write(d.path(), bad).unwrap();
            assert!(store.save(&a).is_err());
            assert_eq!(fs::read_to_string(d.path()).unwrap(), bad);
        }
        fs::write(d.path(), "close_to_tray = false").unwrap();
        let held = File::options()
            .read(true)
            .share_mode(0)
            .open(d.path())
            .unwrap();
        assert!(store.save(&a).is_err());
        drop(held);
        store.save(&a).unwrap();
        let loaded = AppConfig::load_from(&d.path());
        assert!(loaded.show_hidden && !loaded.close_to_tray);
    }

    #[test]
    fn another_process_cannot_save_while_locked_and_can_retry_after_release() {
        const CHILD: &str = "VELO_TEST_CONFIG_STORE_CHILD";
        if let Ok(id) = std::env::var(CHILD) {
            let path = std::env::temp_dir()
                .join(format!("velo-config-{}", id.parse::<u128>().unwrap()))
                .join("velo.toml");
            let (mut b, mut second) = ConfigStore::open(path.clone());
            b.show_hidden = true;
            assert!(second.save(&b).is_err());
            fs::write(path.with_extension("ready"), []).unwrap();
            for _ in 0..100 {
                if second.save(&b).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("lock not released");
        }
        let d = TestDir::new();
        let id =
            d.0.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .strip_prefix("velo-config-")
                .unwrap();
        let (mut a, mut first) = ConfigStore::open(d.path());
        let guard = lock(&d.path()).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact").arg("config::store::tests::another_process_cannot_save_while_locked_and_can_retry_after_release")
            .env(CHILD, id).spawn().unwrap();
        let ready = d.path().with_extension("ready");
        for _ in 0..500 {
            if ready.exists() || child.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(guard);
        assert!(child.wait().unwrap().success());
        assert!(ready.exists());
        a.close_to_tray = false;
        first.save(&a).unwrap();
        let loaded = AppConfig::load_from(&d.path());
        assert!(loaded.show_hidden && !loaded.close_to_tray);
    }
}
