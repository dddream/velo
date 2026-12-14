use image::DynamicImage;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Reads the JPEG EXIF Orientation tag (1..=8) by scanning only the first 64 KB of headers.
/// Returns `1` (normal) if the file is not a JPEG or has no EXIF orientation tag.
pub fn read_jpeg_orientation(path: &Path) -> u16 {
    let Ok(mut f) = File::open(path) else {
        return 1;
    };
    let mut buf = vec![0u8; 65_536];
    let Ok(n) = f.read(&mut buf) else {
        return 1;
    };
    parse_jpeg_orientation_bytes(&buf[..n]).unwrap_or(1)
}

pub fn parse_jpeg_orientation_bytes(data: &[u8]) -> Option<u16> {
    if data.len() < 12 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            return None;
        }
        // Skip padding 0xFF bytes
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            return None;
        }
        let marker = data[pos];
        pos += 1;

        // Start of Scan (SOS) or End of Image (EOI) — headers finished
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        // Standalone markers without length
        if matches!(marker, 0x01 | 0xD0..=0xD7) {
            continue;
        }
        if pos + 2 > data.len() {
            return None;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            return None;
        }
        let seg = &data[pos + 2..pos + seg_len];
        if marker == 0xE1 && seg.len() >= 14 && &seg[0..6] == b"Exif\0\0" {
            if let Some(orient) = parse_tiff_orientation(&seg[6..]) {
                return Some(orient);
            }
        }
        pos += seg_len;
    }
    None
}

fn parse_tiff_orientation(tiff: &[u8]) -> Option<u16> {
    if tiff.len() < 8 {
        return None;
    }
    let little = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |b: &[u8]| -> u16 {
        if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    };
    let read_u32 = |b: &[u8]| -> u32 {
        if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        }
    };

    if read_u16(&tiff[2..4]) != 42 {
        return None;
    }
    let ifd0_off = read_u32(&tiff[4..8]) as usize;
    if ifd0_off + 2 > tiff.len() {
        return None;
    }
    let entry_count = read_u16(&tiff[ifd0_off..ifd0_off + 2]) as usize;
    let mut off = ifd0_off + 2;
    for _ in 0..entry_count {
        if off + 12 > tiff.len() {
            break;
        }
        let tag = read_u16(&tiff[off..off + 2]);
        if tag == 0x0112 {
            let val = read_u16(&tiff[off + 8..off + 10]);
            if (1..=8).contains(&val) {
                return Some(val);
            }
        }
        off += 12;
    }
    None
}

/// Applies the standard EXIF Orientation transform (1..=8) to a decoded `DynamicImage`.
pub fn apply_exif_orientation(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_exif_orientation_le_and_be() {
        // Little-endian EXIF with Orientation = 6 (Rotate 90 CW)
        let mut jpeg_le = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(b"II");
        app1.extend_from_slice(&42u16.to_le_bytes());
        app1.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset
        app1.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        app1.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
        app1.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        app1.extend_from_slice(&1u32.to_le_bytes()); // count = 1
        app1.extend_from_slice(&6u16.to_le_bytes()); // value = 6
        app1.extend_from_slice(&0u16.to_le_bytes());
        let len = (app1.len() + 2) as u16;
        jpeg_le.extend_from_slice(&len.to_be_bytes());
        jpeg_le.extend_from_slice(&app1);
        assert_eq!(parse_jpeg_orientation_bytes(&jpeg_le), Some(6));

        // Big-endian EXIF with Orientation = 8 (Rotate 270 CW)
        let mut jpeg_be = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let mut app1_be = b"Exif\0\0".to_vec();
        app1_be.extend_from_slice(b"MM");
        app1_be.extend_from_slice(&42u16.to_be_bytes());
        app1_be.extend_from_slice(&8u32.to_be_bytes());
        app1_be.extend_from_slice(&1u16.to_be_bytes());
        app1_be.extend_from_slice(&0x0112u16.to_be_bytes());
        app1_be.extend_from_slice(&3u16.to_be_bytes());
        app1_be.extend_from_slice(&1u32.to_be_bytes());
        app1_be.extend_from_slice(&8u16.to_be_bytes());
        app1_be.extend_from_slice(&0u16.to_be_bytes());
        let len_be = (app1_be.len() + 2) as u16;
        jpeg_be.extend_from_slice(&len_be.to_be_bytes());
        jpeg_be.extend_from_slice(&app1_be);
        assert_eq!(parse_jpeg_orientation_bytes(&jpeg_be), Some(8));
    }
}
