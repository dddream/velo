use super::ops::generate_unique_path;
use crate::win::rename_no_replace;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Keep incomplete data on the destination volume. Only publish a finished
/// file, and require explicit consent to replace an existing file.
pub(crate) struct StagedOutput {
    path: PathBuf,
    tool_dir: Option<PathBuf>,
    published: bool,
}

fn reserve<T>(
    dest: &Path,
    create: impl Fn(&Path) -> io::Result<T>,
) -> Result<(PathBuf, T), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dest.with_file_name(format!(".velo-{}-{id}.tmp", std::process::id()));
        if path == dest {
            continue;
        }
        match create(&path) {
            Ok(value) => return Ok((path, value)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", dest.display())),
        }
    }
    Err(format!("無法建立暫存檔: {}", dest.display()))
}

impl StagedOutput {
    pub(crate) fn create(dest: &Path) -> Result<(Self, File), String> {
        let (path, file) = reserve(dest, |p| File::create_new(p))?;
        Ok((
            Self {
                path,
                tool_dir: None,
                published: false,
            },
            file,
        ))
    }

    /// External tools need a new path with a recognizable extension.
    pub(crate) fn for_tool(dest: &Path) -> Result<Self, String> {
        let ext = dest.extension().ok_or("無效的輸出檔名")?;
        let (dir, ()) = reserve(dest, |p| fs::create_dir(p))?;
        Ok(Self {
            path: dir.join("output").with_extension(ext),
            tool_dir: Some(dir),
            published: false,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Only for an explicitly confirmed overwrite in the copy queue.
    pub(crate) fn publish_replace(mut self, dest: &Path) -> io::Result<()> {
        fs::rename(&self.path, dest)?;
        self.published = true;
        Ok(())
    }

    pub(crate) fn publish(mut self, dest: &Path, auto_rename: bool) -> Result<PathBuf, String> {
        if self.tool_dir.is_some() {
            let meta = fs::metadata(&self.path).map_err(|e| format!("{}: {e}", dest.display()))?;
            if !meta.is_file() || meta.len() == 0 {
                return Err(format!("輸出檔案為空: {}", dest.display()));
            }
            File::options()
                .write(true)
                .open(&self.path)
                .and_then(|file| file.sync_all())
                .map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        let mut target = dest.to_owned();
        for _ in 0..32 {
            match rename_no_replace(&self.path, &target) {
                Ok(()) => {
                    self.published = true;
                    return Ok(target);
                }
                Err(e) if auto_rename && e.kind() == io::ErrorKind::AlreadyExists => {
                    target = generate_unique_path(dest);
                }
                Err(e) => return Err(format!("{}: {e}", target.display())),
            }
        }
        Err(format!("同名檔案過多: {}", dest.display()))
    }
}

impl Drop for StagedOutput {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.path);
        }
        if let Some(dir) = &self.tool_dir {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_output_must_exist_and_avoid_name_collisions() {
        let dir = std::env::temp_dir().join(format!("velo-stage-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dst = dir.join("movie.mp4");
        let missing = StagedOutput::for_tool(&dst).unwrap();
        assert!(missing.publish(&dst, true).is_err());
        let empty = StagedOutput::for_tool(&dst).unwrap();
        fs::write(empty.path(), []).unwrap();
        assert!(empty.publish(&dst, true).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let stage = StagedOutput::for_tool(&dst).unwrap();
        fs::write(stage.path(), "converted").unwrap();
        fs::write(&dst, "original").unwrap();
        let published = stage.publish(&dst, true).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"original");
        assert_eq!(fs::read(published).unwrap(), b"converted");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
