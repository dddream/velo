//! Minimal deterministic inputs for the local CLI smoke test. Both archives
//! contain only HELLO.TXT. No bundled binaries or external fixture downloads.

pub(super) const TEXT: &[u8] = b"Hello world!\r\n";

pub(super) fn rar4() -> Vec<u8> {
    fn header(out: &mut Vec<u8>, kind: u8, flags: u16, extra: &[u8]) {
        let mut block = vec![kind];
        block.extend(flags.to_le_bytes());
        block.extend(((7 + extra.len()) as u16).to_le_bytes());
        block.extend(extra);
        out.extend((crc32fast::hash(&block) as u16).to_le_bytes());
        out.extend(block);
    }
    let mut data = b"Rar!\x1a\x07\x00".to_vec();
    header(&mut data, 0x73, 0, &[0; 6]);
    let name = b"HELLO.TXT";
    let mut fields = Vec::new();
    // Packed and unpacked length are identical for a Store record.
    fields.extend((TEXT.len() as u32).to_le_bytes());
    fields.extend((TEXT.len() as u32).to_le_bytes());
    fields.push(2); // Win32
    fields.extend(crc32fast::hash(TEXT).to_le_bytes());
    fields.extend(0x5421_0000u32.to_le_bytes()); // DOS date
    fields.extend([20, 0x30]); // version 2.0 and Store
    fields.extend((name.len() as u16).to_le_bytes());
    fields.extend(32u32.to_le_bytes()); // archive attribute
    fields.extend(name);
    header(&mut data, 0x74, 0x8000, &fields);
    data.extend(TEXT);
    header(&mut data, 0x7b, 0, &[]);
    data
}

pub(super) fn iso9660() -> Vec<u8> {
    const BLOCK: usize = 2048;
    // ISO 9660 stores most integers twice in opposite byte orders.
    fn dual(dst: &mut [u8], value: u32) {
        let n = dst.len() / 2;
        dst[..n].copy_from_slice(&value.to_le_bytes()[..n]);
        dst[n..].copy_from_slice(&value.to_be_bytes()[4 - n..]);
    }
    fn record(name: &[u8], sector: u32, size: usize, flags: u8) -> Vec<u8> {
        let len = (34 + name.len()) & !1;
        let mut row = vec![0; len];
        row[0] = len as u8;
        dual(&mut row[2..10], sector);
        dual(&mut row[10..18], size as u32);
        row[18..25].copy_from_slice(&[124, 1, 1, 0, 0, 0, 0]);
        row[25] = flags;
        dual(&mut row[28..32], 1);
        row[32] = name.len() as u8;
        row[33..33 + name.len()].copy_from_slice(name);
        row
    }
    let mut data = vec![0; BLOCK * 24];
    let root = record(&[0], 20, BLOCK, 2);
    let descriptor = &mut data[16 * BLOCK..17 * BLOCK];
    descriptor[..7].copy_from_slice(b"\x01CD001\x01");
    descriptor[8..72].fill(b' ');
    descriptor[8..12].copy_from_slice(b"VELO");
    descriptor[40..44].copy_from_slice(b"DATA");
    dual(&mut descriptor[80..88], 24);
    dual(&mut descriptor[120..124], 1);
    dual(&mut descriptor[124..128], 1);
    dual(&mut descriptor[128..132], BLOCK as u32);
    dual(&mut descriptor[132..140], 10);
    descriptor[140..144].copy_from_slice(&18u32.to_le_bytes());
    descriptor[148..152].copy_from_slice(&19u32.to_be_bytes());
    descriptor[156..190].copy_from_slice(&root);
    descriptor[813..881].copy_from_slice(&b"2024010100000000\0".repeat(4));
    descriptor[881] = 1;
    data[17 * BLOCK..17 * BLOCK + 7].copy_from_slice(b"\xffCD001\x01");
    data[18 * BLOCK..18 * BLOCK + 10].copy_from_slice(&[1, 0, 20, 0, 0, 0, 1, 0, 0, 0]);
    data[19 * BLOCK..19 * BLOCK + 10].copy_from_slice(&[1, 0, 0, 0, 0, 20, 0, 1, 0, 0]);
    let mut directory = root;
    directory.extend(record(&[1], 20, BLOCK, 2));
    directory.extend(record(b"HELLO.TXT;1", 21, TEXT.len(), 0));
    data[20 * BLOCK..20 * BLOCK + directory.len()].copy_from_slice(&directory);
    data[21 * BLOCK..21 * BLOCK + TEXT.len()].copy_from_slice(TEXT);
    data
}
