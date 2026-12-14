use crate::win::recycle::{re_recycle, restore_recycled, RecycledRecord};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum UndoEntry {
    Rename {
        old_path: PathBuf,
        new_path: PathBuf,
    },
    BatchRename {
        /// (old_path, new_path)
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    Move {
        /// (original_path, moved_dest_path)
        pairs: Vec<(PathBuf, PathBuf)>,
    },
    CreateDir {
        path: PathBuf,
    },
    CreateFile {
        path: PathBuf,
    },
    FastRecycle {
        records: Vec<RecycledRecord>,
    },
}

impl UndoEntry {
    pub fn label(&self) -> String {
        match self {
            UndoEntry::Rename { new_path, .. } => format!(
                "重新命名「{}」",
                new_path.file_name().and_then(|n| n.to_str()).unwrap_or("")
            ),
            UndoEntry::BatchRename { pairs } => format!("批次重新命名 ({} 項)", pairs.len()),
            UndoEntry::Move { pairs } => format!("搬移 ({} 項)", pairs.len()),
            UndoEntry::CreateDir { path } => format!(
                "新建資料夾「{}」",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("")
            ),
            UndoEntry::CreateFile { path } => format!(
                "新建檔案「{}」",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("")
            ),
            UndoEntry::FastRecycle { records } => format!("移至資源回收筒 ({} 項)", records.len()),
        }
    }

    pub fn affected_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let mut push_parent = |p: &Path| {
            if let Some(par) = p.parent() {
                if !dirs.iter().any(|d: &PathBuf| d == par) {
                    dirs.push(par.to_path_buf());
                }
            }
        };
        match self {
            UndoEntry::Rename { old_path, new_path } => {
                push_parent(old_path);
                push_parent(new_path);
            }
            UndoEntry::BatchRename { pairs } | UndoEntry::Move { pairs } => {
                for (a, b) in pairs {
                    push_parent(a);
                    push_parent(b);
                }
            }
            UndoEntry::CreateDir { path } | UndoEntry::CreateFile { path } => {
                push_parent(path);
            }
            UndoEntry::FastRecycle { records } => {
                for r in records {
                    push_parent(&r.original_path);
                }
            }
        }
        dirs
    }
}

pub struct UndoOutcome {
    pub summary: String,
    pub affected_dirs: Vec<PathBuf>,
}

pub struct UndoStack {
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    max_len: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            max_len: 50,
        }
    }
}

impl UndoStack {
    pub fn push(&mut self, entry: UndoEntry) {
        self.redo.clear();
        self.undo.push(entry);
        if self.undo.len() > self.max_len {
            self.undo.remove(0);
        }
    }

    #[cfg(test)]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[cfg(test)]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn peek_undo_label(&self) -> Option<String> {
        self.undo.last().map(UndoEntry::label)
    }

    pub fn peek_redo_label(&self) -> Option<String> {
        self.redo.last().map(UndoEntry::label)
    }

    pub fn undo(&mut self) -> Result<UndoOutcome, String> {
        let Some(entry) = self.undo.pop() else {
            return Err("目前沒有可復原的操作".to_string());
        };
        let label = entry.label();
        let dirs = entry.affected_dirs();

        let res = match &entry {
            UndoEntry::Rename { old_path, new_path } => {
                if old_path.exists() {
                    Err(format!("無法復原：目標「{}」已存在", old_path.display()))
                } else {
                    fs::rename(new_path, old_path).map_err(|e| format!("復原重命名失敗: {}", e))
                }
            }
            UndoEntry::BatchRename { pairs } => {
                let reverse_pairs: Vec<(PathBuf, PathBuf)> =
                    pairs.iter().map(|(o, n)| (n.clone(), o.clone())).collect();
                two_phase_rename_pairs(&reverse_pairs)
            }
            UndoEntry::Move { pairs } => {
                for (orig, moved) in pairs.iter().rev() {
                    if !moved.exists() {
                        return Err(format!("找不到已搬移項目：{}", moved.display()));
                    }
                    if orig.exists() {
                        return Err(format!("原位置已存在同名項目：{}", orig.display()));
                    }
                    if let Some(parent) = orig.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    fs::rename(moved, orig).map_err(|e| format!("復原搬移失敗: {}", e))?;
                }
                Ok(())
            }
            UndoEntry::CreateDir { path } => {
                fs::remove_dir(path)
                    .map_err(|_| "無法復原新建資料夾（資料夾非空或已被移除）".to_string())
            }
            UndoEntry::CreateFile { path } => {
                let meta = fs::metadata(path).map_err(|_| "檔案已不存在".to_string())?;
                if meta.len() > 0 {
                    return Err("安全保護：新建檔案已有內容，取消自動刪除".to_string());
                }
                fs::remove_file(path).map_err(|e| format!("復原新建檔案失敗: {}", e))
            }
            UndoEntry::FastRecycle { records } => {
                for rec in records.iter().rev() {
                    restore_recycled(rec)?;
                }
                Ok(())
            }
        };

        match res {
            Ok(()) => {
                self.redo.push(entry);
                Ok(UndoOutcome {
                    summary: format!("已復原：{}", label),
                    affected_dirs: dirs,
                })
            }
            Err(err) => {
                // Keep entry on stack if failed due to transient obstacle? Drop only if stale,
                // keep it simple and return clear error.
                Err(err)
            }
        }
    }

    pub fn redo(&mut self) -> Result<UndoOutcome, String> {
        let Some(entry) = self.redo.pop() else {
            return Err("目前沒有可重做的操作".to_string());
        };
        let label = entry.label();
        let dirs = entry.affected_dirs();

        let res = match &entry {
            UndoEntry::Rename { old_path, new_path } => {
                if new_path.exists() {
                    Err(format!("無法重做：目標「{}」已存在", new_path.display()))
                } else {
                    fs::rename(old_path, new_path).map_err(|e| format!("重做重命名失敗: {}", e))
                }
            }
            UndoEntry::BatchRename { pairs } => two_phase_rename_pairs(pairs),
            UndoEntry::Move { pairs } => {
                for (orig, moved) in pairs {
                    if !orig.exists() {
                        return Err(format!("找不到來源項目：{}", orig.display()));
                    }
                    if moved.exists() {
                        return Err(format!("目標位置已存在同名項目：{}", moved.display()));
                    }
                    if let Some(parent) = moved.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    fs::rename(orig, moved).map_err(|e| format!("重做搬移失敗: {}", e))?;
                }
                Ok(())
            }
            UndoEntry::CreateDir { path } => {
                fs::create_dir(path).map_err(|e| format!("重做新建資料夾失敗: {}", e))
            }
            UndoEntry::CreateFile { path } => {
                fs::File::create(path)
                    .map(|_| ())
                    .map_err(|e| format!("重做新建檔案失敗: {}", e))
            }
            UndoEntry::FastRecycle { records } => {
                for rec in records {
                    re_recycle(rec)?;
                }
                Ok(())
            }
        };

        res.map(|()| {
            self.undo.push(entry);
            UndoOutcome {
                summary: format!("已重做：{}", label),
                affected_dirs: dirs,
            }
        })
    }
}

fn two_phase_rename_pairs(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(pairs.len());
    for (idx, (from, to)) in pairs.iter().enumerate() {
        let parent = from.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".velo_tmp_undo_{}_{}", stamp, idx));
        if let Err(e) = fs::rename(from, &tmp) {
            for (orig, t, _) in staged.into_iter().rev() {
                let _ = fs::rename(&t, &orig);
            }
            return Err(format!("操作失敗 ({}): {}", from.display(), e));
        }
        staged.push((from.clone(), tmp, to.clone()));
    }

    let mut done: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(staged.len());
    for (orig, tmp, target) in &staged {
        if let Err(e) = fs::rename(tmp, target) {
            for (o, f) in done.into_iter().rev() {
                let _ = fs::rename(&f, &o);
            }
            for (o, t, _) in &staged {
                if t.exists() {
                    let _ = fs::rename(t, o);
                }
            }
            return Err(format!("寫入目標名稱失敗 ({}): {}", target.display(), e));
        }
        done.push((orig.clone(), target.clone()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_undo_redo_rename_and_batch_rename() {
        let dir = std::env::temp_dir().join("velo_test_undo_stack");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p1 = dir.join("a.txt");
        let p2 = dir.join("b.txt");
        let p3 = dir.join("c.txt");
        fs::write(&p1, b"alpha").unwrap();
        fs::write(&p2, b"beta").unwrap();

        // Batch cycle rename: a -> b, b -> c
        let pairs = vec![(p1.clone(), p2.clone()), (p2.clone(), p3.clone())];
        two_phase_rename_pairs(&pairs).unwrap();
        assert!(!p1.exists());
        assert_eq!(fs::read_to_string(&p2).unwrap(), "alpha");
        assert_eq!(fs::read_to_string(&p3).unwrap(), "beta");

        let mut stack = UndoStack::default();
        stack.push(UndoEntry::BatchRename { pairs });
        assert!(stack.can_undo());

        stack.undo().expect("undo batch rename");
        assert_eq!(fs::read_to_string(&p1).unwrap(), "alpha");
        assert_eq!(fs::read_to_string(&p2).unwrap(), "beta");
        assert!(!p3.exists());
        assert!(stack.can_redo());

        stack.redo().expect("redo batch rename");
        assert!(!p1.exists());
        assert_eq!(fs::read_to_string(&p2).unwrap(), "alpha");
        assert_eq!(fs::read_to_string(&p3).unwrap(), "beta");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_undo_create_file_protects_non_empty() {
        let dir = std::env::temp_dir().join("velo_test_undo_file");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let f = dir.join("note.txt");
        fs::File::create(&f).unwrap();
        let mut stack = UndoStack::default();
        stack.push(UndoEntry::CreateFile { path: f.clone() });

        // Write content -> undo should refuse to destroy user data
        fs::write(&f, b"important").unwrap();
        assert!(stack.undo().is_err());
        assert!(f.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
