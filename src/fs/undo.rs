use crate::win::recycle::{re_recycle, restore_recycled, RecycledRecord};
use crate::win::rename_no_replace;
use std::fs;
use std::path::{Path, PathBuf};

/// A merged move can create or remove empty directories without moving the
/// destination directory itself. Replay only the changes we actually made.
#[derive(Debug, Clone)]
pub enum MoveStep {
    Rename(PathBuf, PathBuf),
    CreatedDir(PathBuf),
    RemovedDir(PathBuf),
}

impl MoveStep {
    fn apply(&self, reverse: bool) -> Result<(), String> {
        let (path, result) = match (self, reverse) {
            (Self::Rename(a, b), false) => (b, rename_no_replace(a, b)),
            (Self::Rename(a, b), true) => (a, rename_no_replace(b, a)),
            (Self::CreatedDir(p), false) | (Self::RemovedDir(p), true) => (p, fs::create_dir(p)),
            (Self::CreatedDir(p), true) | (Self::RemovedDir(p), false) => (p, fs::remove_dir(p)),
        };
        result.map_err(|err| format!("搬移失敗 ({}): {}", path.display(), err))
    }
}

fn replay_moves(steps: &[MoveStep], reverse: bool) -> Result<(), String> {
    let step = |i: usize| &steps[if reverse { steps.len() - 1 - i } else { i }];
    for i in 0..steps.len() {
        if let Err(err) = step(i).apply(reverse) {
            for j in (0..i).rev() {
                if let Err(rollback) = step(j).apply(!reverse) {
                    return Err(format!("{}。無法還原所有項目。{}", err, rollback));
                }
            }
            return Err(err);
        }
    }
    Ok(())
}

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
        steps: Vec<MoveStep>,
    },
    /// An operation that cannot be safely reversed must not expose an older
    /// item as the target of Ctrl+Z.
    Unavailable(&'static str),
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
            UndoEntry::Move { steps } => format!("搬移 ({} 個步驟)", steps.len()),
            UndoEntry::Unavailable(reason) => reason.to_string(),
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
            UndoEntry::BatchRename { pairs } => {
                for (a, b) in pairs {
                    push_parent(a);
                    push_parent(b);
                }
            }
            UndoEntry::Move { steps } => {
                for step in steps {
                    match step {
                        MoveStep::Rename(a, b) => {
                            push_parent(a);
                            push_parent(b);
                        }
                        MoveStep::CreatedDir(p) | MoveStep::RemovedDir(p) => push_parent(p),
                    }
                }
            }
            UndoEntry::Unavailable(_) => {}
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

fn replay_recycle(records: &mut Vec<RecycledRecord>, restore: bool) -> Result<(), String> {
    let len = records.len();
    let order_idx = |step: usize| if restore { len - 1 - step } else { step };
    for step in 0..len {
        let idx = order_idx(step);
        let res = if restore {
            restore_recycled(&records[idx])
        } else {
            re_recycle(&records[idx])
        };
        if let Err(err) = res {
            // Roll back already-completed steps in reverse order. If any single rollback
            // fails, drop only the records that could NOT be rolled back so retrying
            // this entry will only touch records still in the pending state.
            let mut stuck_transitioned = Vec::new();
            let mut rollback_errs = Vec::new();
            for prev_step in (0..step).rev() {
                let prev_idx = order_idx(prev_step);
                let rb = if restore {
                    re_recycle(&records[prev_idx])
                } else {
                    restore_recycled(&records[prev_idx])
                };
                if let Err(rb_err) = rb {
                    stuck_transitioned.push(prev_idx);
                    rollback_errs.push(rb_err);
                }
            }
            if !stuck_transitioned.is_empty() {
                stuck_transitioned.sort_unstable();
                for &rm_idx in stuck_transitioned.iter().rev() {
                    records.remove(rm_idx);
                }
                return Err(format!(
                    "{}。部分項目無法回滾：{}",
                    err,
                    rollback_errs.join("；")
                ));
            }
            return Err(err);
        }
    }
    Ok(())
}

impl UndoStack {
    pub fn push(&mut self, entry: UndoEntry) {
        self.redo.clear();
        if matches!(entry, UndoEntry::Unavailable(_)) {
            self.undo.clear();
        }
        self.undo.push(entry);
        if self.undo.len() > self.max_len {
            self.undo.remove(0);
        }
    }

    #[cfg(test)]
    pub fn can_undo(&self) -> bool {
        !matches!(self.undo.last(), None | Some(UndoEntry::Unavailable(_)))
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
        let Some(entry) = self.undo.last_mut() else {
            return Err("目前沒有可復原的操作".to_string());
        };
        match entry {
            UndoEntry::Unavailable(reason) => return Err(reason.to_string()),
            UndoEntry::Rename { old_path, new_path } => {
                rename_no_replace(new_path, old_path)
                    .map_err(|e| format!("復原重命名失敗: {}", e))?;
            }
            UndoEntry::BatchRename { pairs } => {
                let reverse_pairs: Vec<_> =
                    pairs.iter().map(|(o, n)| (n.clone(), o.clone())).collect();
                two_phase_rename_pairs(&reverse_pairs)?;
            }
            UndoEntry::Move { steps } => replay_moves(steps, true)?,
            UndoEntry::CreateDir { path } => {
                fs::remove_dir(path)
                    .map_err(|_| "無法復原新建資料夾（資料夾非空或已被移除）".to_string())?;
            }
            UndoEntry::CreateFile { path } => {
                let meta = fs::metadata(&*path).map_err(|_| "檔案已不存在".to_string())?;
                if meta.len() > 0 {
                    return Err("安全保護：新建檔案已有內容，取消自動刪除".to_string());
                }
                fs::remove_file(&*path).map_err(|e| format!("復原新建檔案失敗: {}", e))?;
            }
            UndoEntry::FastRecycle { records } => {
                replay_recycle(records, true)?;
            }
        }
        let outcome = UndoOutcome {
            summary: format!("已復原：{}", entry.label()),
            affected_dirs: entry.affected_dirs(),
        };
        self.redo.push(self.undo.pop().unwrap());
        Ok(outcome)
    }

    pub fn redo(&mut self) -> Result<UndoOutcome, String> {
        let Some(entry) = self.redo.last_mut() else {
            return Err("目前沒有可重做的操作".to_string());
        };
        match entry {
            UndoEntry::Unavailable(reason) => return Err(reason.to_string()),
            UndoEntry::Rename { old_path, new_path } => {
                rename_no_replace(old_path, new_path)
                    .map_err(|e| format!("重做重命名失敗: {}", e))?;
            }
            UndoEntry::BatchRename { pairs } => two_phase_rename_pairs(pairs)?,
            UndoEntry::Move { steps } => replay_moves(steps, false)?,
            UndoEntry::CreateDir { path } => {
                fs::create_dir(path).map_err(|e| format!("重做新建資料夾失敗: {}", e))?;
            }
            UndoEntry::CreateFile { path } => {
                fs::File::create_new(path).map_err(|e| format!("重做新建檔案失敗: {}", e))?;
            }
            UndoEntry::FastRecycle { records } => {
                replay_recycle(records, false)?;
            }
        }
        let outcome = UndoOutcome {
            summary: format!("已重做：{}", entry.label()),
            affected_dirs: entry.affected_dirs(),
        };
        self.undo.push(self.redo.pop().unwrap());
        Ok(outcome)
    }
}

/// Stage all sources, then publish using non-replacing renames. On failure,
/// return finalized items to staging before restoring the original names.
pub fn two_phase_rename_pairs(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);

    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(pairs.len());
    let restore = |staged: &[(PathBuf, PathBuf, PathBuf)], mut msg: String| {
        for (orig, tmp, _) in staged.iter().rev() {
            if let Err(err) = rename_no_replace(tmp, orig) {
                msg.push_str(&format!(
                    "。無法還原 {}，暫存檔 {} ({})",
                    orig.display(),
                    tmp.display(),
                    err
                ));
            }
        }
        msg
    };
    for (idx, (from, to)) in pairs.iter().enumerate() {
        let parent = from.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".velo_tmp_ren_{}_{}_{}_{}", pid, seq, stamp, idx));
        if let Err(e) = rename_no_replace(from, &tmp) {
            return Err(restore(
                &staged,
                format!("操作失敗 ({}): {}", from.display(), e),
            ));
        }
        staged.push((from.clone(), tmp, to.clone()));
    }

    for (i, (_, tmp, target)) in staged.iter().enumerate() {
        if let Err(e) = rename_no_replace(tmp, target) {
            let mut msg = format!("寫入目標名稱失敗 ({}): {}", target.display(), e);
            let mut rollback = staged.clone();
            for fi in (0..i).rev() {
                let (_, f_tmp, f_target) = &staged[fi];
                if let Err(error) = rename_no_replace(f_target, f_tmp) {
                    msg.push_str(&format!(
                        "。無法移回暫存檔 {} ({})",
                        f_target.display(),
                        error
                    ));
                    // Do not restore an unrelated file occupying this staging path.
                    rollback.remove(fi);
                }
            }
            return Err(restore(&rollback, msg));
        }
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

    #[test]
    fn test_two_phase_rename_rolls_back_losslessly_on_existing_target() {
        let dir = std::env::temp_dir().join("velo_test_two_phase_rollback");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let existing = dir.join("existing.txt");
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        fs::write(&existing, b"DO_NOT_OVERWRITE").unwrap();

        // Pair 1 moves a -> new_a (succeeds), Pair 2 collides with `existing` (must fail + rollback pair 1)
        let pairs = vec![
            (a.clone(), dir.join("new_a.txt")),
            (b.clone(), existing.clone()),
        ];
        assert!(two_phase_rename_pairs(&pairs).is_err());

        // Everything must be restored identically, with zero temp files left behind
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        assert_eq!(fs::read_to_string(&existing).unwrap(), "DO_NOT_OVERWRITE");
        assert!(!dir.join("new_a.txt").exists());
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".__velo_tmp_"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_fast_recycle_partial_undo_rolls_back_and_retries_cleanly() {
        let dir =
            std::env::temp_dir().join(format!("velo_test_undo_recycle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bin = dir.join("fake_bin");
        fs::create_dir_all(&bin).unwrap();

        let orig1 = dir.join("one.txt");
        let orig2 = dir.join("two.txt");
        let r1 = bin.join("$R111111.txt");
        let i1 = bin.join("$I111111.txt");
        let r2 = bin.join("$R222222.txt");
        let i2 = bin.join("$I222222.txt");
        fs::write(&r1, b"ONE").unwrap();
        fs::write(&i1, b"meta1").unwrap();
        fs::write(&r2, b"TWO").unwrap();
        fs::write(&i2, b"meta2").unwrap();

        // Obstruct orig1 so restoring record[1] (two.txt) succeeds first, then record[0] (one.txt) fails!
        fs::write(&orig1, b"BLOCKER").unwrap();

        let mut stack = UndoStack::default();
        stack.push(UndoEntry::FastRecycle {
            records: vec![
                RecycledRecord {
                    original_path: orig1.clone(),
                    r_path: r1.clone(),
                    i_path: i1.clone(),
                    i_bytes: b"meta1".to_vec(),
                },
                RecycledRecord {
                    original_path: orig2.clone(),
                    r_path: r2.clone(),
                    i_path: i2.clone(),
                    i_bytes: b"meta2".to_vec(),
                },
            ],
        });

        assert!(stack.undo().is_err());
        // two.txt MUST have been rolled back into fake_bin so a retry succeeds cleanly
        assert!(!orig2.exists());
        assert!(r2.exists());
        assert_eq!(fs::read(&orig1).unwrap(), b"BLOCKER");

        // Remove obstruction and retry undo -> both restore cleanly, then redo works too!
        fs::remove_file(&orig1).unwrap();
        stack.undo().expect("retry undo should succeed");
        assert_eq!(fs::read(&orig1).unwrap(), b"ONE");
        assert_eq!(fs::read(&orig2).unwrap(), b"TWO");
        assert!(!r1.exists() && !r2.exists());

        stack.redo().expect("redo after retry should succeed");
        assert!(!orig1.exists() && !orig2.exists());
        assert!(r1.exists() && r2.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
