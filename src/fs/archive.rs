use crc32fast::Hasher as Crc32;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const LOCAL_FILE_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const UTF8_FLAG: u16 = 0x0800;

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

    let mut items: Vec<(String, Option<PathBuf>)> = Vec::new();
    for src in sources {
        let base_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "item".to_string());
        collect_zip_entries(src, &base_name, &mut items)?;
    }

    if items.len() > u16::MAX as usize {
        return Err("檔案總數超過標準 ZIP 65,535 項上限（請改用 7-Zip 壓縮）".to_string());
    }

    let mut out = File::create(dest_zip).map_err(|e| format!("建立 ZIP 失敗: {}", e))?;
    let res = write_zip_body(&mut out, &items);
    if let Err(e) = res {
        drop(out);
        let _ = fs::remove_file(dest_zip);
        return Err(e);
    }
    Ok(items.len())
}

fn write_zip_body(out: &mut File, items: &[(String, Option<PathBuf>)]) -> Result<(), String> {
    let mut central: Vec<CentralEntry> = Vec::with_capacity(items.len());
    let mut offset: u64 = 0;

    for (rel_name, file_path) in items {
        let is_dir = file_path.is_none();
        let name_bytes = rel_name.as_bytes().to_vec();
        if name_bytes.len() > u16::MAX as usize {
            return Err("檔名過長，超過 ZIP 標頭上限".to_string());
        }
        let (method, crc, comp_data, uncomp_len) = if let Some(fp) = file_path {
            let raw = fs::read(fp).map_err(|e| format!("讀取 {} 失敗: {}", fp.display(), e))?;
            let mut hasher = Crc32::new();
            hasher.update(&raw);
            let crc = hasher.finalize();
            let uncomp_len = raw.len();

            // Skip deflate for tiny files or already-compressed media
            let ext = fp
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let skip_deflate = uncomp_len < 64
                || matches!(
                    ext.as_str(),
                    "zip" | "7z" | "rar" | "gz" | "jpg" | "jpeg" | "png" | "webp" | "heic" | "mp4" | "mkv" | "mp3"
                );
            if skip_deflate {
                (0u16, crc, raw, uncomp_len)
            } else {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
                enc.write_all(&raw)
                    .map_err(|e| format!("壓縮失敗: {}", e))?;
                let compressed = enc.finish().map_err(|e| format!("壓縮完成失敗: {}", e))?;
                if compressed.len() < raw.len() {
                    (8u16, crc, compressed, uncomp_len)
                } else {
                    (0u16, crc, raw, uncomp_len)
                }
            }
        } else {
            (0u16, 0u32, Vec::new(), 0usize)
        };

        if offset > u32::MAX as u64 || comp_data.len() > u32::MAX as usize || uncomp_len > u32::MAX as usize
        {
            return Err("單檔或壓縮檔超過 4GB 標準 ZIP 上限".to_string());
        }

        let local_offset = offset as u32;
        let comp_size = comp_data.len() as u32;
        let uncomp_size = uncomp_len as u32;

        // Local File Header (30 bytes + filename)
        let mut hdr = Vec::with_capacity(30 + name_bytes.len());
        hdr.extend_from_slice(&LOCAL_FILE_SIG.to_le_bytes());
        hdr.extend_from_slice(&20u16.to_le_bytes()); // version needed 2.0
        hdr.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        hdr.extend_from_slice(&method.to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes()); // mod time
        hdr.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        hdr.extend_from_slice(&crc.to_le_bytes());
        hdr.extend_from_slice(&comp_size.to_le_bytes());
        hdr.extend_from_slice(&uncomp_size.to_le_bytes());
        hdr.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes()); // extra len
        hdr.extend_from_slice(&name_bytes);

        out.write_all(&hdr).map_err(|e| e.to_string())?;
        out.write_all(&comp_data).map_err(|e| e.to_string())?;
        offset = offset
            .checked_add((hdr.len() + comp_data.len()) as u64)
            .ok_or_else(|| "壓縮檔超過 4GB 標準 ZIP 上限".to_string())?;

        central.push(CentralEntry {
            name_bytes,
            method,
            crc,
            comp_size,
            uncomp_size,
            local_offset,
            is_dir,
        });
    }

    if offset > u32::MAX as u64 {
        return Err("壓縮檔超過 4GB 標準 ZIP 上限（請改用 7-Zip）".to_string());
    }
    let cd_offset = offset as u32;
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
) -> Result<(), String> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    // Never follow symlinks or NTFS junctions to prevent infinite recursion loops
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        let dir_name = if rel_prefix.ends_with('/') {
            rel_prefix.to_string()
        } else {
            format!("{}/", rel_prefix)
        };
        out.push((dir_name.clone(), None));
        let entries = fs::read_dir(path).map_err(|e| format!("讀取資料夾失敗: {}", e))?;
        for ent in entries.flatten() {
            let child = ent.path();
            let name = ent.file_name().to_string_lossy().into_owned();
            let child_rel = format!("{}{}", dir_name, name);
            collect_zip_entries(&child, &child_rel, out)?;
        }
    } else if meta.is_file() {
        out.push((rel_prefix.to_string(), Some(path.to_path_buf())));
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
                    || s.chars()
                        .any(|c| (c as u32) < 0x20 || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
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

const MAX_EXTRACT_ENTRY_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB per file safety cap against ZIP bombs

/// Pure-Rust ZIP / CBZ extractor supporting Stored (0) and Deflate (8) with ZIP-Slip & ZIP-bomb protection.
pub fn extract_zip_to(zip_path: &Path, dest_dir: &Path) -> Result<usize, String> {
    let data = fs::read(zip_path).map_err(|e| format!("讀取 ZIP 失敗: {}", e))?;
    if data.len() < 22 {
        return Err("無效的 ZIP 檔案".to_string());
    }

    // Locate EOCD signature scanning backward (supports up to 64KB archive comment)
    let search_start = data.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=data.len() - 22)
        .rev()
        .find(|&p| u32::from_le_bytes(data[p..p + 4].try_into().unwrap()) == EOCD_SIG)
        .ok_or_else(|| "找不到 ZIP 目錄結尾 (EOCD)".to_string())?;

    let total_entries_u16 =
        u16::from_le_bytes(data[eocd_pos + 10..eocd_pos + 12].try_into().unwrap());
    let cd_offset_u32 =
        u32::from_le_bytes(data[eocd_pos + 16..eocd_pos + 20].try_into().unwrap());
    if total_entries_u16 == u16::MAX || cd_offset_u32 == u32::MAX {
        return Err("此壓縮檔為 ZIP64 格式，請安裝並使用 7-Zip 解壓縮".to_string());
    }
    let total_entries = total_entries_u16 as usize;
    let cd_offset = cd_offset_u32 as usize;

    fs::create_dir_all(dest_dir).map_err(|e| format!("建立目的資料夾失敗: {}", e))?;

    let mut pos = cd_offset;
    let mut extracted = 0usize;

    for _ in 0..total_entries {
        if pos.checked_add(46).is_none_or(|end| end > data.len()) {
            break;
        }
        let sig = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
        if sig != CENTRAL_DIR_SIG {
            break;
        }
        let flags = u16::from_le_bytes(data[pos + 8..pos + 10].try_into().unwrap());
        let method = u16::from_le_bytes(data[pos + 10..pos + 12].try_into().unwrap());
        let expected_crc = u32::from_le_bytes(data[pos + 16..pos + 20].try_into().unwrap());
        let comp_size = u32::from_le_bytes(data[pos + 20..pos + 24].try_into().unwrap()) as usize;
        let uncomp_size = u32::from_le_bytes(data[pos + 24..pos + 28].try_into().unwrap()) as u64;
        let name_len = u16::from_le_bytes(data[pos + 28..pos + 30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(data[pos + 30..pos + 32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(data[pos + 32..pos + 34].try_into().unwrap()) as usize;
        let local_off = u32::from_le_bytes(data[pos + 42..pos + 46].try_into().unwrap()) as usize;

        if pos
            .checked_add(46)
            .and_then(|v| v.checked_add(name_len))
            .is_none_or(|end| end > data.len())
        {
            break;
        }
        let raw_name = String::from_utf8_lossy(&data[pos + 46..pos + 46 + name_len]).into_owned();
        let Some(next_pos) = pos
            .checked_add(46)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .and_then(|v| v.checked_add(comment_len))
        else {
            break;
        };
        pos = next_pos;

        let is_dir_entry = raw_name.ends_with('/') || raw_name.ends_with('\\');
        let Some(subpath) = safe_zip_subpath(&raw_name) else {
            continue;
        };
        let target_path = dest_dir.join(subpath);

        if is_dir_entry {
            let _ = fs::create_dir_all(&target_path);
            continue;
        }

        if (flags & 0x0001) != 0 {
            return Err(format!("檔案 {} 已加密，請使用 7-Zip 解壓縮", raw_name));
        }
        if uncomp_size > MAX_EXTRACT_ENTRY_BYTES {
            return Err(format!("檔案 {} 解壓後大小超過安全上限", raw_name));
        }

        if local_off.checked_add(30).is_none_or(|end| end > data.len()) {
            continue;
        }
        let lsig = u32::from_le_bytes(data[local_off..local_off + 4].try_into().unwrap());
        if lsig != LOCAL_FILE_SIG {
            continue;
        }
        let l_name_len =
            u16::from_le_bytes(data[local_off + 26..local_off + 28].try_into().unwrap()) as usize;
        let l_extra_len =
            u16::from_le_bytes(data[local_off + 28..local_off + 30].try_into().unwrap()) as usize;
        let Some(data_start) = local_off
            .checked_add(30)
            .and_then(|v| v.checked_add(l_name_len))
            .and_then(|v| v.checked_add(l_extra_len))
        else {
            continue;
        };
        if data_start
            .checked_add(comp_size)
            .is_none_or(|end| end > data.len())
        {
            continue;
        }
        let payload = &data[data_start..data_start + comp_size];

        let decoded = match method {
            0 => payload.to_vec(),
            8 => {
                let cap = uncomp_size.clamp(64 * 1024, MAX_EXTRACT_ENTRY_BYTES);
                let mut dec = DeflateDecoder::new(payload).take(cap.saturating_add(1));
                let mut out = Vec::with_capacity((uncomp_size as usize).min(4 * 1024 * 1024));
                dec.read_to_end(&mut out)
                    .map_err(|e| format!("解壓 {} 失敗: {}", raw_name, e))?;
                if out.len() as u64 > cap {
                    return Err(format!("檔案 {} 解壓後超出預期大小（疑似壓縮炸彈）", raw_name));
                }
                out
            }
            other => {
                return Err(format!("不支援的 ZIP 壓縮演算法 ({})", other));
            }
        };

        let mut hasher = Crc32::new();
        hasher.update(&decoded);
        if hasher.finalize() != expected_crc && expected_crc != 0 {
            return Err(format!("檔案 {} CRC 校驗失敗", raw_name));
        }

        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target_path, &decoded).map_err(|e| format!("寫入 {} 失敗: {}", raw_name, e))?;
        extracted += 1;
    }

    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_zip_subpath_blocks_zip_slip() {
        assert_eq!(safe_zip_subpath("folder/測試.txt"), Some(PathBuf::from("folder/測試.txt")));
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
        let base = std::env::temp_dir().join("velo_test_zip_rt");
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("資料夾A");
        let out_dir = base.join("extracted");
        fs::create_dir_all(&src_dir).unwrap();

        let txt_content = "Hello Velo ZIP! ".repeat(200);
        fs::write(src_dir.join("筆記.txt"), &txt_content).unwrap();
        let zip_file = base.join("archive.zip");

        let count = compress_paths_to_zip(std::slice::from_ref(&src_dir), &zip_file).expect("compress");
        assert!(count >= 2);

        let ext_count = extract_zip_to(&zip_file, &out_dir).expect("extract");
        assert_eq!(ext_count, 1);

        let restored = fs::read_to_string(out_dir.join("資料夾A").join("筆記.txt")).unwrap();
        assert_eq!(restored, txt_content);

        let _ = fs::remove_dir_all(&base);
    }
}
