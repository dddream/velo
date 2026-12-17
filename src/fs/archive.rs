use super::staged_output::StagedOutput;
use crc32fast::Hasher as Crc32;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const LOCAL_FILE_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const UTF8_FLAG: u16 = 0x0800;

const MAX_ENTRY_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = u32::MAX as u64 - 1;
const LIMIT_MSG: &str = "內建 ZIP 上限為單檔 1 GiB，總大小須少於 4 GiB。請使用 7-Zip。";

fn check_size(total: &mut u64, size: u64) -> Result<(), String> {
    if size > MAX_ENTRY_BYTES || *total > MAX_ARCHIVE_BYTES - size {
        return Err(LIMIT_MSG.to_string());
    }
    *total += size;
    Ok(())
}

// Check exact lengths in both directions. Do not buffer entire files, or
// trust the declared size to allocate memory or determine a valid checksum.
fn stream_entry(mut src: impl Read, mut dst: impl Write, expected: u64) -> Result<u32, String> {
    let mut crc = Crc32::new();
    let mut remaining = expected;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = src.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        remaining = remaining.checked_sub(n as u64).ok_or("檔案超出預期大小")?;
        crc.update(&buf[..n]);
        dst.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    if remaining != 0 {
        return Err("檔案未完整讀取".into());
    }
    Ok(crc.finalize())
}

struct CentralEntry {
    name_bytes: Vec<u8>,
    method: u16,
    crc: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
    is_dir: bool,
}

/// Pure-Rust ZIP archive creator supporting nested folders, UTF-8 filenames, and SIMD Deflate.
pub fn compress_paths_to_zip(sources: &[PathBuf], dest_zip: &Path) -> Result<usize, String> {
    if sources.is_empty() {
        return Err("No items selected".to_string());
    }

    let mut items = Vec::new();
    let mut total = 0;
    for src in sources {
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("無效的來源檔名")?;
        collect_zip_entries(src, name, &mut items, &mut total)?;
    }
    let (stage, mut out) = StagedOutput::create(dest_zip)?;
    write_zip_body(&mut out, &items)?;
    out.sync_all().map_err(|e| e.to_string())?;
    drop(out);
    stage.publish(dest_zip, false)?;
    Ok(items.len())
}

fn write_zip_body(out: &mut File, items: &[(String, Option<PathBuf>)]) -> Result<(), String> {
    let mut central = Vec::with_capacity(items.len());
    let mut total = 0;
    for (rel_name, file_path) in items {
        let name_bytes = rel_name.as_bytes().to_vec();
        let local_offset = out.stream_position().map_err(|e| e.to_string())?;
        if local_offset > MAX_ARCHIVE_BYTES {
            return Err(LIMIT_MSG.into());
        }
        let input = file_path
            .as_ref()
            .map(File::open)
            .transpose()
            .map_err(|e| format!("讀取 {rel_name} 失敗: {e}"))?;
        let size = match &input {
            Some(f) => f.metadata().map_err(|e| e.to_string())?.len(),
            None => 0,
        };
        check_size(&mut total, size)?;
        let ext = Path::new(rel_name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let store = size < 64
            || matches!(
                ext.as_str(),
                "zip"
                    | "7z"
                    | "rar"
                    | "gz"
                    | "jpg"
                    | "jpeg"
                    | "png"
                    | "webp"
                    | "heic"
                    | "mp4"
                    | "mkv"
                    | "mp3"
            );
        let method = if store { 0u16 } else { 8u16 };

        // Reserve CRC and compressed size, then patch them after streaming.
        let mut hdr = Vec::with_capacity(30 + name_bytes.len());
        hdr.extend_from_slice(&LOCAL_FILE_SIG.to_le_bytes());
        hdr.extend_from_slice(&20u16.to_le_bytes());
        hdr.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        hdr.extend_from_slice(&method.to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes());
        hdr.extend_from_slice(&0x5421u16.to_le_bytes());
        hdr.extend_from_slice(&[0; 8]);
        hdr.extend_from_slice(&(size as u32).to_le_bytes());
        hdr.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes());
        hdr.extend_from_slice(&name_bytes);
        out.write_all(&hdr).map_err(|e| e.to_string())?;
        let crc = match input {
            None => 0,
            Some(src) if store => stream_entry(src, &mut *out, size)?,
            Some(src) => {
                let mut enc = DeflateEncoder::new(&mut *out, Compression::fast());
                let crc = stream_entry(src, &mut enc, size)?;
                enc.finish().map_err(|e| e.to_string())?;
                crc
            }
        };
        let end = out.stream_position().map_err(|e| e.to_string())?;
        if end > MAX_ARCHIVE_BYTES {
            return Err(LIMIT_MSG.into());
        }
        let comp_size = (end - local_offset - hdr.len() as u64) as u32;
        if size > 0 {
            out.seek(SeekFrom::Start(local_offset + 14))
                .map_err(|e| e.to_string())?;
            out.write_all(&crc.to_le_bytes())
                .map_err(|e| e.to_string())?;
            out.write_all(&comp_size.to_le_bytes())
                .map_err(|e| e.to_string())?;
            out.seek(SeekFrom::Start(end)).map_err(|e| e.to_string())?;
        }
        central.push(CentralEntry {
            name_bytes,
            method,
            crc,
            comp_size,
            uncomp_size: size as u32,
            local_offset: local_offset as u32,
            is_dir: file_path.is_none(),
        });
    }
    let cd_offset = out.stream_position().map_err(|e| e.to_string())? as u32;
    let mut cd_size: u32 = 0;

    for e in &central {
        let mut rec = Vec::with_capacity(46 + e.name_bytes.len());
        rec.extend_from_slice(&CENTRAL_DIR_SIG.to_le_bytes());
        rec.extend_from_slice(&20u16.to_le_bytes()); // version made by
        rec.extend_from_slice(&20u16.to_le_bytes()); // version needed
        rec.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        rec.extend_from_slice(&e.method.to_le_bytes());
        rec.extend_from_slice(&0u16.to_le_bytes());
        rec.extend_from_slice(&0x5421u16.to_le_bytes());
        rec.extend_from_slice(&e.crc.to_le_bytes());
        rec.extend_from_slice(&e.comp_size.to_le_bytes());
        rec.extend_from_slice(&e.uncomp_size.to_le_bytes());
        rec.extend_from_slice(&(e.name_bytes.len() as u16).to_le_bytes());
        rec.extend_from_slice(&0u16.to_le_bytes()); // extra
        rec.extend_from_slice(&0u16.to_le_bytes()); // comment
        rec.extend_from_slice(&0u16.to_le_bytes()); // disk
        rec.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        let ext_attr: u32 = if e.is_dir { 0x10 } else { 0x20 };
        rec.extend_from_slice(&ext_attr.to_le_bytes());
        rec.extend_from_slice(&e.local_offset.to_le_bytes());
        rec.extend_from_slice(&e.name_bytes);

        out.write_all(&rec).map_err(|e| e.to_string())?;
        cd_size = cd_size
            .checked_add(rec.len() as u32)
            .ok_or_else(|| "ZIP 中央目錄超過 4GB 上限".to_string())?;
    }

    if u64::from(cd_offset) + u64::from(cd_size) + 22 > MAX_ARCHIVE_BYTES {
        return Err(LIMIT_MSG.into());
    }
    // End of Central Directory (22 bytes)
    let count = central.len() as u16;
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&EOCD_SIG.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&cd_offset.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    out.write_all(&eocd).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;

    Ok(())
}

fn collect_zip_entries(
    path: &Path,
    rel_prefix: &str,
    out: &mut Vec<(String, Option<PathBuf>)>,
    total: &mut u64,
) -> Result<(), String> {
    if out.len() >= (u16::MAX - 1) as usize || rel_prefix.len() >= u16::MAX as usize {
        return Err("項目數或檔名長度超出內建 ZIP 上限，請使用 7-Zip".into());
    }
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(format!("無法壓縮連結或重新分析點: {}", path.display()));
    }
    if meta.is_dir() {
        let dir_name = format!("{rel_prefix}/");
        out.push((dir_name.clone(), None));
        let entries = fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for ent in entries {
            let ent = ent.map_err(|e| format!("{}: {e}", path.display()))?;
            let name = ent
                .file_name()
                .into_string()
                .map_err(|_| "無效的來源檔名")?;
            collect_zip_entries(&ent.path(), &format!("{dir_name}{name}"), out, total)?;
        }
    } else if meta.is_file() {
        check_size(total, meta.len())?;
        out.push((rel_prefix.to_string(), Some(path.to_path_buf())));
    } else {
        return Err(format!("無法壓縮: {}", path.display()));
    }
    Ok(())
}

fn is_windows_reserved_name(seg: &str) -> bool {
    let base = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Sanitizes an archive entry path to strictly prevent ZIP-Slip directory traversal,
/// NTFS Alternate Data Streams (`:`), and Windows reserved device names.
pub fn safe_zip_subpath(raw_name: &str) -> Option<PathBuf> {
    let normalized = raw_name.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.contains(':')
                    || s.ends_with('.')
                    || s.ends_with(' ')
                    || s.chars().any(|c| {
                        (c as u32) < 0x20 || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')
                    })
                    || is_windows_reserved_name(&s)
                {
                    return None;
                }
                clean.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn u16_at(buf: &[u8], pos: usize) -> u16 {
    u16::from_le_bytes(buf[pos..pos + 2].try_into().unwrap())
}

fn u32_at(buf: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(buf[pos..pos + 4].try_into().unwrap())
}

fn read_at(file: &mut (impl Read + Seek), offset: u64, data: &mut [u8]) -> Result<(), String> {
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(data))
        .map_err(|e| format!("讀取 ZIP 失敗: {e}"))
}

fn ensure_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
            Ok(())
        }
        Ok(_) => Err(format!("目的地不是普通資料夾: {}", dir.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(dir).map_err(|e| format!("建立 {} 失敗: {e}", dir.display()))
        }
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

// Both the viewer and extractor use the same bounded record parser. The
// viewer reads just the central directory until a file is previewed.
pub(super) struct ZipDirectory {
    pub start: u64,
    pub end: u64,
    pub count: u16,
}

pub(super) struct ZipMember {
    pub name: String,
    pub size: u64,
    pub compressed: u64,
    pub flags: u16,
    pub method: u16,
    expected_crc: u32,
    local_offset: u64,
}

impl ZipDirectory {
    pub fn read(file: &mut (impl Read + Seek)) -> Result<Self, String> {
        let len = file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        if len > MAX_ARCHIVE_BYTES {
            return Err(LIMIT_MSG.into());
        }
        if len < 22 {
            return Err("無效的 ZIP 檔案".into());
        }
        // Read at most the 22-byte end record and the longest possible comment.
        let tail_start = len.saturating_sub(65_557);
        let mut tail = vec![0; (len - tail_start) as usize];
        read_at(file, tail_start, &mut tail)?;
        let end = (0..=tail.len() - 22)
            .rev()
            .find(|&p| {
                u32_at(&tail, p) == EOCD_SIG
                    && p + 22 + u16_at(&tail, p + 20) as usize == tail.len()
            })
            .ok_or("找不到 ZIP 目錄結尾")?;
        let count = u16_at(&tail, end + 10);
        let cd_size = u32_at(&tail, end + 12) as u64;
        let cd_start = u32_at(&tail, end + 16) as u64;
        if count == u16::MAX
            || cd_start == u32::MAX as u64
            || cd_size == u32::MAX as u64
            || u32_at(&tail, end + 4) != 0
            || count != u16_at(&tail, end + 8)
        {
            return Err("分卷或 ZIP64 格式，請使用 7-Zip 解壓縮".into());
        }
        let cd_end = tail_start + end as u64;
        if cd_start + cd_size != cd_end {
            return Err("ZIP 中央目錄範圍錯誤".into());
        }

        Ok(Self {
            start: cd_start,
            end: cd_end,
            count,
        })
    }

    // The caller supplies a reader at *pos. The next position skips any
    // extra fields and comments without trusting their declared lengths.
    pub fn member(&self, mut input: impl Read, pos: &mut u64) -> Result<ZipMember, String> {
        let mut header = [0; 46];
        input.read_exact(&mut header).map_err(|e| e.to_string())?;
        if u32_at(&header, 0) != CENTRAL_DIR_SIG || u16_at(&header, 34) != 0 {
            return Err("ZIP 中央目錄損壞或分卷，請使用 7-Zip".into());
        }
        let flags = u16_at(&header, 8);
        let method = u16_at(&header, 10);
        let expected_crc = u32_at(&header, 16);
        let compressed = u32_at(&header, 20) as u64;
        let size = u32_at(&header, 24) as u64;
        let name_len = u16_at(&header, 28) as u64;
        let extra = u16_at(&header, 30) as u64;
        let comment = u16_at(&header, 32) as u64;
        let local_offset = u32_at(&header, 42) as u64;
        *pos += 46 + name_len + extra + comment;
        if *pos > self.end || local_offset + 30 > self.start {
            return Err("ZIP 項目範圍錯誤".into());
        }
        let mut name = vec![0; name_len as usize];
        input.read_exact(&mut name).map_err(|e| e.to_string())?;

        let name = String::from_utf8(name).map_err(|_| "檔名不是 UTF-8，請使用 7-Zip")?;
        Ok(ZipMember {
            name,
            size,
            compressed,
            flags,
            method,
            expected_crc,
            local_offset,
        })
    }
}

impl ZipMember {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with(['/', '\\'])
    }

    pub fn validate_local(
        &self,
        file: &mut (impl Read + Seek),
        cd_start: u64,
    ) -> Result<(), String> {
        let raw = &self.name;
        let name_len = raw.len() as u64;
        let (flags, method, local_offset) = (self.flags, self.method, self.local_offset);
        let (compressed, size) = (self.compressed, self.size);
        if flags & 1 != 0 {
            return Err(format!("檔案 {raw} 已加密，請使用 7-Zip 解壓縮"));
        }
        if !matches!(method, 0 | 8) {
            return Err(format!("不支援的 ZIP 壓縮演算法 ({method})，請使用 7-Zip"));
        }
        let mut local = [0; 30];
        read_at(file, local_offset, &mut local)?;
        let start = local_offset + 30 + name_len + u16_at(&local, 28) as u64;
        if u32_at(&local, 0) != LOCAL_FILE_SIG
            || u16_at(&local, 8) != method
            || u16_at(&local, 6) & 1 != 0
            || u16_at(&local, 26) as u64 != name_len
            || start + compressed > cd_start
            || (method == 0 && compressed != size)
        {
            return Err(format!("ZIP 檔頭或長度錯誤: {raw}"));
        }
        let mut local_name = vec![0; raw.len()];
        file.read_exact(&mut local_name)
            .map_err(|e| e.to_string())?;
        if local_name != raw.as_bytes() {
            return Err(format!("ZIP 檔名不一致: {raw}"));
        }

        file.seek(SeekFrom::Start(start))
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // Requires validate_local on the same reader immediately before copying.
    pub fn copy_data(&self, file: impl Read, output: impl Write) -> Result<(), String> {
        let raw = &self.name;
        let (size, compressed, method) = (self.size, self.compressed, self.method);
        let payload = file.take(compressed);
        let crc = if method == 0 {
            stream_entry(payload, output, size)?
        } else {
            let mut dec = DeflateDecoder::new(payload);
            let crc = stream_entry(&mut dec, output, size)?;
            if dec.total_in() != compressed {
                return Err(format!("壓縮資料長度錯誤: {raw}"));
            }
            crc
        };
        if crc != self.expected_crc {
            return Err(format!("檔案 {raw} CRC 校驗失敗"));
        }

        Ok(())
    }
}

/// Pure-Rust ZIP / CBZ extractor supporting Stored (0) and Deflate (8).
/// Files are checked and committed individually, never over existing data.
pub fn extract_zip_to(zip_path: &Path, dest_dir: &Path) -> Result<usize, String> {
    let mut file = File::open(zip_path).map_err(|e| format!("讀取 ZIP 失敗: {e}"))?;
    let directory = ZipDirectory::read(&mut file)?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("建立目的資料夾失敗: {e}"))?;
    ensure_dir(dest_dir)?;
    let mut pos = directory.start;
    let mut total = 0;
    let mut extracted = 0;
    for _ in 0..directory.count {
        file.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let member = directory.member(&mut file, &mut pos)?;
        let raw = &member.name;
        let relative = safe_zip_subpath(raw).ok_or_else(|| format!("無效的 ZIP 路徑: {raw}"))?;
        check_size(&mut total, member.size)?;
        member.validate_local(&mut file, directory.start)?;
        let is_dir = member.is_dir();
        let mut dir = dest_dir.to_owned();
        let parents = if is_dir {
            relative.as_path()
        } else {
            relative.parent().ok_or("無效的 ZIP 路徑")?
        };
        for part in parents {
            dir.push(part);
            ensure_dir(&dir)?;
        }
        if is_dir {
            if member.size != 0 || member.expected_crc != 0 {
                return Err(format!("ZIP 資料夾項目錯誤: {raw}"));
            }
            continue;
        }

        let target = dest_dir.join(relative);
        let (stage, mut output) = StagedOutput::create(&target)?;
        member.copy_data(&mut file, &mut output)?;
        output.flush().map_err(|e| e.to_string())?;
        drop(output);
        stage.publish(&target, true)?;
        extracted += 1;
    }
    if pos != directory.end {
        return Err("ZIP 中央目錄項目數量不符".into());
    }
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("velo-zip-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn zip_existing_file_is_preserved_during_creation_and_extraction() {
        let base = work("collision");
        let a = base.join("notes.txt");
        let z = base.join("notes.zip");
        fs::write(&a, "v1").unwrap();
        compress_paths_to_zip(std::slice::from_ref(&a), &z).unwrap();
        fs::write(&a, "v2").unwrap();
        assert!(compress_paths_to_zip(std::slice::from_ref(&a), &z).is_err());
        assert_eq!(extract_zip_to(&z, &base).unwrap(), 1);
        assert_eq!(extract_zip_to(&z, &base).unwrap(), 1);
        assert_eq!(fs::read(&a).unwrap(), b"v2");
        for name in ["notes (1).txt", "notes (2).txt"] {
            assert_eq!(fs::read(base.join(name)).unwrap(), b"v1");
        }
        assert_eq!(fs::read_dir(&base).unwrap().count(), 4);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn zip_blocked_directory_and_missing_source_report_errors() {
        let base = work("blocked");
        let empty = base.join("in");
        let z = base.join("test.zip");
        assert!(compress_paths_to_zip(std::slice::from_ref(&empty), &z).is_err());
        assert!(!z.exists());
        fs::create_dir(&empty).unwrap();
        assert_eq!(compress_paths_to_zip(&[empty], &z).unwrap(), 1);
        let out = base.join("out");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("in"), "occupied").unwrap();
        assert!(extract_zip_to(&z, &out).is_err());
        assert_eq!(fs::read(out.join("in")).unwrap(), b"occupied");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn zip_corrupt_records_and_failed_checksums_do_not_publish_the_file() {
        let base = work("invalid");
        let a = base.join("notes.txt");
        let z = base.join("test.zip");
        let out = base.join("out");
        fs::write(&a, "v1").unwrap();
        compress_paths_to_zip(&[a], &z).unwrap();
        let data = fs::read(&z).unwrap();
        let central = u32_at(&data, data.len() - 6) as usize;
        for i in [0, central, central + 16, central + 20, central + 24] {
            let mut corrupt = data.clone();
            corrupt[i] ^= 1;
            fs::write(&z, corrupt).unwrap();
            assert!(extract_zip_to(&z, &out).is_err());
            assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
        }
        let mut wrong_count = data.clone();
        let end = data.len() - 22;
        wrong_count[end + 8] = 2;
        wrong_count[end + 10] = 2;
        fs::write(&z, wrong_count).unwrap();
        assert!(extract_zip_to(&z, &out).is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn zip_limits_and_stream_length_are_enforced() {
        let mut total = 0;
        check_size(&mut total, MAX_ENTRY_BYTES).unwrap();
        assert!(check_size(&mut total, MAX_ENTRY_BYTES + 1)
            .unwrap_err()
            .contains("7-Zip"));
        total = MAX_ARCHIVE_BYTES;
        assert!(check_size(&mut total, 1).is_err());
        let data = vec![42; 150_000];
        let mut copy = Vec::new();
        assert_eq!(
            stream_entry(&data[..], &mut copy, data.len() as u64).unwrap(),
            crc32fast::hash(&data)
        );
        assert_eq!(copy, data);
        assert!(stream_entry(&data[..], std::io::sink(), 1).is_err());
        assert!(stream_entry(&data[..], std::io::sink(), 150_001).is_err());
    }

    #[test]
    fn test_safe_zip_subpath_blocks_zip_slip() {
        assert_eq!(
            safe_zip_subpath("folder/測試.txt"),
            Some(PathBuf::from("folder/測試.txt"))
        );
        assert_eq!(safe_zip_subpath("../evil.exe"), None);
        assert_eq!(safe_zip_subpath("a/../../evil.exe"), None);
        assert_eq!(safe_zip_subpath("/etc/passwd"), None);
        assert_eq!(safe_zip_subpath(r"C:\Windows\bad.dll"), None);
        assert_eq!(safe_zip_subpath("dir/file.txt:ads.exe"), None);
        assert_eq!(safe_zip_subpath("dir/CON.txt"), None);
        assert_eq!(safe_zip_subpath("dir/NUL"), None);
        assert_eq!(safe_zip_subpath("dir/trailing."), None);
    }

    #[test]
    fn test_zip_compress_and_extract_roundtrip_unicode() {
        let base = work("unicode");
        let src_dir = base.join("資料夾A");
        let out_dir = base.join("extracted");
        fs::create_dir_all(&src_dir).unwrap();

        let txt_content = "Hello Velo ZIP! ".repeat(200);
        fs::write(src_dir.join("筆記.txt"), &txt_content).unwrap();
        let zip_file = base.join("archive.zip");

        let count =
            compress_paths_to_zip(std::slice::from_ref(&src_dir), &zip_file).expect("compress");
        assert!(count >= 2);

        let ext_count = extract_zip_to(&zip_file, &out_dir).expect("extract");
        assert_eq!(ext_count, 1);

        let restored = fs::read_to_string(out_dir.join("資料夾A").join("筆記.txt")).unwrap();
        assert_eq!(restored, txt_content);

        let _ = fs::remove_dir_all(&base);
    }
}
