//! An archive directory tree for read-only navigation. Nodes have numeric identities
//! so duplicate filenames stay distinct and names never become host paths.
mod seven_zip;

use super::archive::{safe_zip_subpath, ZipDirectory, ZipMember};
use crate::model::natural_cmp;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::AtomicBool;

const MAX_INDEX: u64 = 16 * 1024 * 1024;
const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_NAME: usize = 4096;
const MAX_TEXT: u64 = 64 * 1024;
const MAX_PACKED_TEXT: u64 = 128 * 1024;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum BrowseError {
    Open,
    Invalid,
    Limit,
    Locked,
    Unsupported,
    TooLarge,
    Binary,
    Damaged,
    NeedCli,
    ExternalInvalid,
    Timeout,
    Unavailable,
}

enum Member {
    Zip(ZipMember),
    External(seven_zip::ExternalMember),
}

enum Backend {
    Native { directory_start: u64 },
    SevenZip(seven_zip::Archive),
}

#[derive(Default)]
pub(crate) struct Node {
    pub name: String,
    pub parent: usize,
    pub children: Vec<usize>,
    pub size: u64,
    pub packed: u64,
    search_name: String,
    member: Option<Member>,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.member.is_none()
    }

    pub fn locked(&self) -> bool {
        match self.member.as_ref() {
            Some(Member::Zip(entry)) => entry.flags & 1 != 0,
            Some(Member::External(entry)) => entry.locked,
            None => false,
        }
    }

    fn text_member(&self) -> Result<&ZipMember, BrowseError> {
        let Some(Member::Zip(entry)) = &self.member else {
            return Err(BrowseError::Unsupported);
        };
        if self.locked() {
            return Err(BrowseError::Locked);
        }
        if !matches!(entry.method, 0 | 8) {
            return Err(BrowseError::Unsupported);
        }
        if entry.size > MAX_TEXT || entry.compressed > MAX_PACKED_TEXT {
            return Err(BrowseError::TooLarge);
        }
        Ok(entry)
    }
}

pub(crate) struct ZipIndex {
    pub nodes: Vec<Node>,
    backend: Backend,
}

struct Tree {
    nodes: Vec<Node>,
    folders: HashMap<(usize, String), usize>,
}

impl Tree {
    fn new() -> Self {
        Self {
            nodes: vec![Node::default()],
            folders: HashMap::new(),
        }
    }

    fn add(
        &mut self,
        path: &Path,
        size: u64,
        packed: u64,
        member: Option<Member>,
    ) -> Result<(), BrowseError> {
        let mut parts = path.iter().peekable();
        let mut parent = 0;
        let mut depth = 0;
        let dir = member.is_none();
        while let Some(part) = parts.next() {
            depth += 1;
            if depth > MAX_DEPTH || self.nodes.len() >= MAX_NODES {
                return Err(BrowseError::Limit);
            }
            let name = part.to_str().ok_or(BrowseError::Invalid)?.to_string();
            if !dir {
                self.nodes[parent].size = self.nodes[parent]
                    .size
                    .checked_add(size)
                    .ok_or(BrowseError::Limit)?;
                self.nodes[parent].packed = self.nodes[parent]
                    .packed
                    .checked_add(packed)
                    .ok_or(BrowseError::Limit)?;
            }
            let is_file = !dir && parts.peek().is_none();
            let id = self.nodes.len();
            if !is_file {
                let folder = *self.folders.entry((parent, name.clone())).or_insert(id);
                if folder != id {
                    parent = folder;
                    continue;
                }
            }
            self.nodes[parent].children.push(id);
            let mut node = Node {
                search_name: name.to_lowercase(),
                name,
                parent,
                ..Default::default()
            };
            if is_file {
                node.size = size;
                node.packed = packed;
                node.member = member;
                self.nodes.push(node);
                break;
            }
            self.nodes.push(node);
            parent = id;
        }
        Ok(())
    }

    fn finish(self, backend: Backend) -> ZipIndex {
        let mut nodes = self.nodes;
        for i in 0..nodes.len() {
            let mut children = std::mem::take(&mut nodes[i].children);
            children.sort_by(|&a, &b| {
                let (a, b) = (&nodes[a], &nodes[b]);
                b.is_dir()
                    .cmp(&a.is_dir())
                    .then_with(|| natural_cmp(&a.name, &b.name))
            });
            nodes[i].children = children;
        }
        ZipIndex { nodes, backend }
    }
}

impl ZipIndex {
    pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Self, BrowseError> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "zip" | "cbz" => Self::read(&mut File::open(path).map_err(|_| BrowseError::Open)?),
            "7z" | "rar" | "iso" => seven_zip::open(path, cancel),
            _ => Err(BrowseError::Unsupported),
        }
    }

    fn read(file: &mut (impl Read + Seek)) -> Result<Self, BrowseError> {
        let dir = ZipDirectory::read(file).map_err(|_| BrowseError::Invalid)?;
        let len = dir.end - dir.start;
        if len > MAX_INDEX {
            return Err(BrowseError::Limit);
        }
        // One sequential read avoids thousands of round trips on network drives.
        let mut data = vec![0; len as usize];
        file.seek(SeekFrom::Start(dir.start))
            .and_then(|_| file.read_exact(&mut data))
            .map_err(|_| BrowseError::Open)?;
        let mut pos = dir.start;
        let mut tree = Tree::new();
        for _ in 0..dir.count {
            let reader = &data[(pos - dir.start) as usize..];
            let member = dir
                .member(reader, &mut pos)
                .map_err(|_| BrowseError::Invalid)?;
            if member.name.len() > MAX_NAME {
                return Err(BrowseError::Limit);
            }
            let dir = member.is_dir();
            if dir && member.size != 0 {
                return Err(BrowseError::Invalid);
            }
            let path = safe_zip_subpath(&member.name).ok_or(BrowseError::Invalid)?;
            tree.add(
                &path,
                member.size,
                member.compressed,
                (!dir).then_some(Member::Zip(member)),
            )?;
        }
        if pos != dir.end {
            return Err(BrowseError::Invalid);
        }
        Ok(tree.finish(Backend::Native {
            directory_start: dir.start,
        }))
    }

    pub fn has_packed_sizes(&self) -> bool {
        // Solid archives may report a single packed size for an entire block.
        matches!(self.backend, Backend::Native { .. })
    }

    pub fn filter(&self, folder: usize, query: &str) -> Vec<usize> {
        let needle = query.trim().to_lowercase();
        self.nodes[folder]
            .children
            .iter()
            .copied()
            .filter(|&i| self.nodes[i].search_name.contains(&needle))
            .collect()
    }

    pub fn preview(
        &self,
        path: &Path,
        id: usize,
        cancel: &AtomicBool,
    ) -> Result<String, BrowseError> {
        let node = self.nodes.get(id).ok_or(BrowseError::Unavailable)?;
        if let Backend::SevenZip(archive) = &self.backend {
            let Some(Member::External(entry)) = &node.member else {
                return Err(BrowseError::Unavailable);
            };
            return archive
                .preview(path, entry, node.size, cancel)
                .and_then(decode_text);
        }
        let member = node.text_member()?;
        let mut file = File::open(path).map_err(|_| BrowseError::Open)?;
        self.read_text(&mut file, member)
    }

    fn read_text(
        &self,
        file: &mut (impl Read + Seek),
        entry: &ZipMember,
    ) -> Result<String, BrowseError> {
        // Validation compares the original local name, output length and CRC
        // again, including when the archive changed after it was opened.
        let mut bytes = Vec::with_capacity(entry.size as usize);
        let Backend::Native { directory_start } = self.backend else {
            return Err(BrowseError::Invalid);
        };
        entry
            .validate_local(file, directory_start)
            .and_then(|_| entry.copy_data(file, &mut bytes))
            .map_err(|_| BrowseError::Damaged)?;
        decode_text(bytes)
    }
}

fn decode_text(bytes: Vec<u8>) -> Result<String, BrowseError> {
    let text = String::from_utf8(bytes).map_err(|_| BrowseError::Binary)?;
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err(BrowseError::Binary);
    }
    Ok(text.trim_start_matches('\u{feff}').replace("\r\n", "\n"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::{write::DeflateEncoder, Compression};
    use std::io::{Cursor, Write};

    pub(crate) fn sample_index() -> ZipIndex {
        ZipIndex::read(&mut zip(
            &[("docs/README.md", b"title"), ("empty/", b"")],
            false,
        ))
        .unwrap()
    }

    // In-memory classic ZIP with optional Deflate, no filesystem or external tool.
    fn zip(entries: &[(&str, &[u8])], deflate: bool) -> Cursor<Vec<u8>> {
        let mut data = Vec::new();
        let mut directory = Vec::new();
        for &(name, plain) in entries {
            let offset = data.len() as u32;
            let payload = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
                enc.write_all(plain).unwrap();
                enc.finish().unwrap()
            } else {
                plain.to_vec()
            };
            let mut local = [0u8; 30];
            local[..4].copy_from_slice(b"PK\x03\x04");
            local[4] = 20;
            local[7] = 8;
            local[8] = if deflate { 8 } else { 0 };
            local[14..18].copy_from_slice(&crc32fast::hash(plain).to_le_bytes());
            local[18..22].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            local[22..26].copy_from_slice(&(plain.len() as u32).to_le_bytes());
            local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
            data.extend(local);
            data.extend(name.as_bytes());
            data.extend(payload);
            let mut central = [0u8; 46];
            central[..4].copy_from_slice(b"PK\x01\x02");
            central[6..32].copy_from_slice(&local[4..30]);
            central[42..46].copy_from_slice(&offset.to_le_bytes());
            directory.extend(central);
            directory.extend(name.as_bytes());
        }
        let count = (entries.len() as u16).to_le_bytes();
        let mut end = [0u8; 22];
        end[..4].copy_from_slice(b"PK\x05\x06");
        end[8..10].copy_from_slice(&count);
        end[10..12].copy_from_slice(&count);
        end[12..16].copy_from_slice(&(directory.len() as u32).to_le_bytes());
        end[16..20].copy_from_slice(&(data.len() as u32).to_le_bytes());
        data.extend(directory);
        data.extend(end);
        Cursor::new(data)
    }

    #[test]
    fn implicit_folders_natural_order_and_duplicate_names() {
        let mut data = zip(
            &[
                ("file10", b"ten"),
                ("file2", b"two"),
                ("docs/子目錄/Note.TXT", b"one"),
                ("docs/", b""),
                ("docs/子目錄/Note.TXT", b"two"),
                ("empty/", b""),
            ],
            false,
        );
        let index = ZipIndex::read(&mut data).unwrap();
        let root = index.filter(0, "");
        let names: Vec<_> = root.iter().map(|&i| index.nodes[i].name.as_str()).collect();
        assert_eq!(names, ["docs", "empty", "file2", "file10"]);
        assert_eq!(index.nodes[root[0]].size, 6);
        assert_eq!(index.nodes[0].size, 12);
        let nested = index.filter(root[0], "子")[0];
        assert_eq!(index.nodes[nested].parent, root[0]);
        let items = index.filter(nested, "  nOTE.txt ");
        assert_eq!(items.len(), 2);
        for (id, expected) in items.into_iter().zip(["one", "two"]) {
            assert_eq!(
                index
                    .read_text(&mut data, index.nodes[id].text_member().unwrap())
                    .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn text_is_size_limited_and_verified_before_display() {
        let large = vec![b'x'; MAX_TEXT as usize + 1];
        let mut data = zip(
            &[
                ("a", "\u{feff}一\r\n二".as_bytes()),
                ("b", b"abc\0def"),
                ("c", &large),
            ],
            true,
        );
        let index = ZipIndex::read(&mut data).unwrap();
        let a = index.nodes[1].text_member().unwrap();
        assert_eq!(index.read_text(&mut data, a).unwrap(), "一\n二");
        let b = index.nodes[2].text_member().unwrap();
        assert_eq!(index.read_text(&mut data, b), Err(BrowseError::Binary));
        assert!(matches!(
            index.nodes[3].text_member(),
            Err(BrowseError::TooLarge)
        ));
        data.get_mut()[31] ^= 0x80;
        assert_eq!(index.read_text(&mut data, a), Err(BrowseError::Damaged));
    }

    #[test]
    fn empty_invalid_and_excessively_deep_archives() {
        assert!(ZipIndex::read(&mut zip(&[], false))
            .unwrap()
            .filter(0, "")
            .is_empty());
        for unsafe_name in ["../item", r"C:\item", "a/b:stream"] {
            assert!(matches!(
                ZipIndex::read(&mut zip(&[(unsafe_name, b"")], false)),
                Err(BrowseError::Invalid)
            ));
        }
        let deep = format!("{}leaf", "sub/".repeat(MAX_DEPTH));
        assert!(matches!(
            ZipIndex::read(&mut zip(&[(&deep, b"")], false)),
            Err(BrowseError::Limit)
        ));
        assert!(ZipIndex::read(&mut Cursor::new(b"truncated")).is_err());
    }
}
