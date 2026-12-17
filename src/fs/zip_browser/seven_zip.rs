//! Optional, read-only 7-Zip CLI backend. Archive contents travel through
//! pipes only. No shell, GUI, list files, output paths or interactive input.
use super::{
    safe_zip_subpath, Backend, BrowseError, Member, Tree, ZipIndex, MAX_INDEX, MAX_NAME, MAX_TEXT,
};
use crate::win::external_tools::detect_7zip_cli;
use std::collections::HashMap;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub(super) struct ExternalMember {
    path: String,
    pub locked: bool,
    crc: Option<u32>,
    previewable: bool,
}

pub(super) struct Archive {
    exe: PathBuf,
    stamp: (u64, SystemTime),
}

fn stamp(path: &Path) -> Result<(u64, SystemTime), BrowseError> {
    let info = path.metadata().map_err(|_| BrowseError::Open)?;
    Ok((info.len(), info.modified().map_err(|_| BrowseError::Open)?))
}

pub(super) fn open(path: &Path, cancel: &AtomicBool) -> Result<ZipIndex, BrowseError> {
    let exe = detect_7zip_cli().ok_or(BrowseError::NeedCli)?;
    Archive::load(exe, path, cancel)
}

impl Archive {
    fn load(exe: PathBuf, path: &Path, cancel: &AtomicBool) -> Result<ZipIndex, BrowseError> {
        let archive = Self {
            exe,
            stamp: stamp(path)?,
        };
        let listing = archive.run(path, None, MAX_INDEX, cancel)?;
        let data = std::str::from_utf8(&listing).map_err(|_| BrowseError::ExternalInvalid)?;
        let tree = parse_listing(data)?;
        Ok(tree.finish(Backend::SevenZip(archive)))
    }

    pub(super) fn preview(
        &self,
        path: &Path,
        member: &ExternalMember,
        size: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, BrowseError> {
        if member.locked {
            return Err(BrowseError::Locked);
        }
        if !member.previewable {
            return Err(BrowseError::Unavailable);
        }
        if size > MAX_TEXT {
            return Err(BrowseError::TooLarge);
        }
        if self.stamp != stamp(path)? {
            return Err(BrowseError::Damaged);
        }
        let bytes = self.run(path, Some(&member.path), size, cancel)?;
        if bytes.len() as u64 != size
            || member.crc.is_some_and(|crc| crc32fast::hash(&bytes) != crc)
        {
            return Err(BrowseError::Damaged);
        }
        Ok(bytes)
    }

    fn run(
        &self,
        path: &Path,
        member: Option<&str>,
        limit: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, BrowseError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(BrowseError::Unavailable);
        }
        let mut cmd = Command::new(&self.exe);
        if member.is_some() {
            cmd.args(["x", "-so"]);
        } else {
            cmd.args(["l", "-slt", "-ba"]);
        }
        // -spd and -- keep member names literal, including @names and leading dashes.
        cmd.args([
            "-sccUTF-8",
            "-bsp0",
            "-bse0",
            "-p-",
            "-ssc",
            "-spd",
            "-r-",
            "-mmt=1",
            "--",
        ])
        .arg(path);
        if let Some(name) = member {
            cmd.arg(name);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|_| BrowseError::NeedCli)?;
        let timeout = Duration::from_secs(if member.is_some() { 10 } else { 30 });
        let result = bounded_output(&mut child, limit, timeout, cancel);
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let bytes = result?;
        if self.stamp != stamp(path)? {
            return Err(BrowseError::Damaged);
        }
        Ok(bytes)
    }
}

// A separate pipe reader allows cancellation and timeouts even if 7-Zip
// stalls before writing its first byte, e.g. while decoding a solid block.
fn bounded_output(
    child: &mut Child,
    limit: u64,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, BrowseError> {
    let stdout = child.stdout.take().ok_or(BrowseError::Open)?;
    let start = Instant::now();
    let reader = std::thread::Builder::new()
        .name("velo-7z-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            stdout
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| BrowseError::Open)?;
            if bytes.len() as u64 > limit {
                Err(BrowseError::Limit)
            } else {
                Ok(bytes)
            }
        })
        .map_err(|_| BrowseError::Open)?;
    let mut reader = Some(reader);
    let mut output = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(BrowseError::Unavailable);
        }
        if start.elapsed() >= timeout {
            return Err(BrowseError::Timeout);
        }
        if reader.as_ref().is_some_and(|t| t.is_finished()) {
            let handle = reader.take().ok_or(BrowseError::Open)?;
            output = Some(handle.join().map_err(|_| BrowseError::Open)??);
        }
        if let Some(status) = child.try_wait().map_err(|_| BrowseError::Open)? {
            if !status.success() {
                return Err(BrowseError::ExternalInvalid);
            }
            if let Some(bytes) = output {
                return Ok(bytes);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[derive(Default)]
struct Record<'a> {
    path: Option<&'a str>,
    size: Option<u64>,
    folder: bool,
    encrypted: bool,
    link: bool,
    crc: Option<u32>,
}

impl<'a> Record<'a> {
    fn field(&mut self, line: &'a str) -> Result<(), BrowseError> {
        let (key, value) = line.split_once(" = ").ok_or(BrowseError::ExternalInvalid)?;
        match key {
            "Path" if self.path.is_none() => self.path = Some(value),
            "Size" if self.size.is_none() => {
                self.size = Some(value.parse().map_err(|_| BrowseError::ExternalInvalid)?)
            }
            "Size" | "Path" => return Err(BrowseError::ExternalInvalid),
            "Attributes" => {
                self.folder |= value.starts_with('D') || value.contains(" d");
                self.link |= value.contains(" l") || value.starts_with('L');
            }
            "Folder" => self.folder |= value == "+",
            "Encrypted" => self.encrypted |= value == "+",
            "Symbolic Link" | "Hard Link" => self.link |= !value.is_empty(),
            "Alternate Stream" => self.link |= value == "+",
            "CRC" if !value.is_empty() => {
                self.crc =
                    Some(u32::from_str_radix(value, 16).map_err(|_| BrowseError::ExternalInvalid)?)
            }
            _ => {}
        }
        Ok(())
    }

    fn append(
        self,
        tree: &mut Tree,
        files: &mut HashMap<PathBuf, usize>,
    ) -> Result<(), BrowseError> {
        let raw = self.path.ok_or(BrowseError::ExternalInvalid)?;
        if raw.len() > MAX_NAME {
            return Err(BrowseError::Limit);
        }
        let path = safe_zip_subpath(raw).ok_or(BrowseError::ExternalInvalid)?;
        if self.folder || raw.ends_with(['/', '\\']) {
            return tree.add(&path, 0, 0, None);
        }
        let size = self.size.ok_or(BrowseError::ExternalInvalid)?;
        // 7-Zip can select by name only. Do not combine duplicates into one preview.
        let duplicate = files.get(&path).copied();
        if let Some(id) = duplicate {
            if let Some(Member::External(old)) = &mut tree.nodes[id].member {
                old.previewable = false;
            }
        }
        let entry = ExternalMember {
            path: raw.to_owned(),
            locked: self.encrypted,
            crc: self.crc,
            previewable: !self.link && duplicate.is_none(),
        };
        tree.add(&path, size, 0, Some(Member::External(entry)))?;
        files.insert(path, tree.nodes.len() - 1);
        Ok(())
    }
}

fn parse_listing(data: &str) -> Result<Tree, BrowseError> {
    let mut tree = Tree::new();
    let mut files = HashMap::new();
    let mut record = None;
    for line in data
        .trim_start_matches('\u{feff}')
        .lines()
        .chain(std::iter::once(""))
    {
        if line.is_empty() {
            if let Some(item) = record.take() {
                Record::append(item, &mut tree, &mut files)?;
            }
        } else {
            record.get_or_insert_with(Record::default).field(line)?;
        }
    }
    Ok(tree)
}

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_iso_rar_and_solid_7z_properties() {
        let tree = parse_listing(concat!(
            "Path = boot\r\nFolder = +\r\nSize = 0\r\n\r\n",
            "Path = boot\\setup.txt\r\nFolder = -\r\nSize = 3\r\nPacked Size = 3\r\n\r\n",
            "Path = Notes\r\nAttributes = D\r\nSize = 0\r\n\r\n",
            "Path = Notes\\說明.txt\r\nSize = 127\r\nEncrypted = +\r\nCRC = 9FC0DD22\r\n\r\n",
            "Path = Notes\\two.txt\r\nSize = 56\r\nPacked Size = \r\nBlock = 0"
        ))
        .unwrap();
        assert_eq!(tree.nodes[0].size, 186);
        assert_eq!(tree.nodes[0].children.len(), 2);
        assert_eq!(tree.nodes[3].size, 183);
        assert!(tree.nodes[4].locked());
        assert_eq!(tree.nodes[4].name, "說明.txt");
        assert_eq!(tree.nodes[5].parent, 3);
    }

    #[test]
    fn rejects_ambiguous_records_and_unsafe_paths() {
        for data in [
            "Path = ../secret\nSize = 4",
            "Path = C:\\data\nSize = 4",
            "Path = file:stream\nSize = 4",
            "Path = file\nSize = unknown",
            "Path = file\nPath = second\nSize = 1",
            "Path = file\nSize = 4\nSize = 2",
            "Path = file\nSize = 2\nCRC = ???",
            "Path = file\nSize = 18446744073709551615\n\nPath = two\nSize = 1",
        ] {
            assert!(parse_listing(data).is_err(), "{data}");
        }
        let tree = parse_listing(
            "Path = same\nSize = 2\n\nPath = same\nSize = 3\n\nPath = symlink\nSize = 0\nSymbolic Link = target"
        ).unwrap();
        assert_eq!(tree.nodes.len(), 4);
        for node in &tree.nodes[1..] {
            assert!(matches!(&node.member, Some(Member::External(entry)) if !entry.previewable));
        }
    }

    #[test]
    #[ignore = "requires installed 7-Zip CLI"]
    fn installed_7zip_browser_reads_rar_and_iso() {
        let exe = PathBuf::from(r"C:\Program Files\7-Zip\7z.exe");
        let dir = std::env::temp_dir().join(format!("velo-rar-iso-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let cancel = AtomicBool::new(false);
        for (name, data) in [
            ("store.rar", fixtures::rar4()),
            ("disc.iso", fixtures::iso9660()),
        ] {
            let archive = dir.join(name);
            fs::write(&archive, data).unwrap();
            let index = Archive::load(exe.clone(), &archive, &cancel).unwrap();
            assert_eq!(index.nodes[0].size, fixtures::TEXT.len() as u64);
            let id = index.filter(0, "hello.txt")[0];
            assert_eq!(
                index.preview(&archive, id, &cancel).unwrap(),
                "Hello world!\n"
            );
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires installed 7-Zip CLI"]
    fn installed_7zip_browser_reads_text_without_extracting_or_prompting() {
        let exe = PathBuf::from(r"C:\Program Files\7-Zip\7z.exe");
        let dir = std::env::temp_dir().join(format!("velo-7z-read-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("docs")).unwrap();
        let greeting = "Read only\n唯讀";
        fs::write(dir.join("docs").join("說明 = 1.txt"), greeting).unwrap();
        fs::write(dir.join("@list.txt"), "literal name").unwrap();
        fs::write(dir.join("-switch.txt"), "literal switch").unwrap();
        fs::write(dir.join("large.txt"), vec![b'A'; MAX_TEXT as usize + 1]).unwrap();
        let make = |name: &str, extra: &[&str]| {
            let archive = dir.join(name);
            let status = Command::new(&exe)
                .current_dir(&dir)
                .args(["a", "-t7z", "-mx=1", "-bd"])
                .args(extra)
                .arg(&archive)
                .args(["--", "docs", "@list.txt", "-switch.txt", "large.txt"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .unwrap();
            assert!(status.success());
            archive
        };
        let plain = make("data.7z", &[]);
        let locked = make("locked.7z", &["-pTestFixture"]);
        let hidden = make("hidden.7z", &["-pTestFixture", "-mhe=on"]);
        fs::remove_dir_all(dir.join("docs")).unwrap();
        for name in ["@list.txt", "-switch.txt", "large.txt"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        let cancel = AtomicBool::new(false);
        let index = Archive::load(exe.clone(), &plain, &cancel).unwrap();
        let folder = index.filter(0, "docs")[0];
        let id = index.filter(folder, "說明")[0];
        assert_eq!(index.preview(&plain, id, &cancel).unwrap(), greeting);
        for (query, expected) in [("@list", "literal name"), ("-switch", "literal switch")] {
            let id = index.filter(0, query)[0];
            assert_eq!(index.preview(&plain, id, &cancel).unwrap(), expected);
        }
        let big = index.filter(0, "large")[0];
        assert_eq!(
            index.preview(&plain, big, &cancel),
            Err(BrowseError::TooLarge)
        );
        let encrypted = Archive::load(exe.clone(), &locked, &cancel).unwrap();
        let id = encrypted.filter(0, "@list")[0];
        assert_eq!(
            encrypted.preview(&locked, id, &cancel),
            Err(BrowseError::Locked)
        );
        assert!(matches!(
            Archive::load(exe, &hidden, &cancel),
            Err(BrowseError::ExternalInvalid)
        ));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::remove_dir_all(dir).unwrap();
    }
}
