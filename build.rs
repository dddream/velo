// Pure-Rust Windows PE/COFF `.rsrc` & Win32 `.res` icon generator (zero build dependencies, zero external rc/windres).
// Embeds a crisp multi-resolution Velo icon (16, 24, 32, 48, 64, 128, 256 px) into `velo.exe`
// on both `x86_64-pc-windows-msvc` (link.exe via native `.res` / cvtres) and `x86_64-pc-windows-gnu` (ld.lld via COFF `.o`).

include!("src/app_icon_art.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/app_icon_art.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".to_string());
    let (machine, reloc_type): (u16, u16) = match arch.as_str() {
        "x86_64" => (0x8664, 0x0003), // IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB
        "x86" => (0x014C, 0x0007),    // IMAGE_FILE_MACHINE_I386, IMAGE_REL_I386_DIR32NB
        "aarch64" => (0xAA64, 0x0002), // IMAGE_FILE_MACHINE_ARM64, IMAGE_REL_ARM64_ADDR32NB
        _ => return,
    };

    let sizes: &[u32] = &[16, 24, 32, 48, 64, 128, 256];
    let mut icon_payloads: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        let rgba = render_velo_icon_rgba(sz);
        let dib = encode_win32_icon_dib(&rgba, sz);
        icon_payloads.push((sz, dib));
    }

    // Build RT_GROUP_ICON payload (GRPICONDIR + N * 14-byte GRPICONDIRENTRY)
    let mut group_payload = Vec::with_capacity(6 + icon_payloads.len() * 14);
    group_payload.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    group_payload.extend_from_slice(&1u16.to_le_bytes()); // idType = 1 (Icon)
    group_payload.extend_from_slice(&(icon_payloads.len() as u16).to_le_bytes());
    for (idx, (sz, dib)) in icon_payloads.iter().enumerate() {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        group_payload.push(dim); // bWidth
        group_payload.push(dim); // bHeight
        group_payload.push(0u8); // bColorCount
        group_payload.push(0u8); // bReserved
        group_payload.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        group_payload.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        group_payload.extend_from_slice(&(dib.len() as u32).to_le_bytes()); // dwBytesInRes
        group_payload.extend_from_slice(&((idx + 1) as u16).to_le_bytes()); // nId (RT_ICON ID)
    }

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // Link only into the `velo` executable (avoids interfering with test harness binaries).
    // MSVC `link.exe` natively converts `.res` via `cvtres` into canonical `.rsrc$01`/`.rsrc$02`
    // and binds `IMAGE_DIRECTORY_ENTRY_RESOURCE`; GNU `ld.lld` consumes the COFF `.rsrc` `.o` directly.
    if target_env == "msvc" {
        let res_bytes = build_win32_res(&icon_payloads, &group_payload);
        let res_path = out_dir.join("velo_app_icon.res");
        std::fs::write(&res_path, res_bytes).expect("write velo_app_icon.res");
        println!("cargo:rustc-link-arg-bin=velo={}", res_path.display());
    } else {
        let (rsrc_section, reloc_offsets) = build_rsrc_section(&icon_payloads, &group_payload);
        let coff_obj = build_coff_rsrc_object(machine, reloc_type, &rsrc_section, &reloc_offsets);
        let obj_path = out_dir.join("velo_app_icon.o");
        std::fs::write(&obj_path, coff_obj).expect("write velo_app_icon.o");
        println!("cargo:rustc-link-arg-bin=velo={}", obj_path.display());
    }
}

fn push_res_entry(
    buf: &mut Vec<u8>,
    res_type: u16,
    res_id: u16,
    mem_flags: u16,
    lang: u16,
    data: &[u8],
) {
    buf.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    buf.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize (32 bytes for numeric TYPE + NAME)
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes()); // TYPE ordinal marker
    buf.extend_from_slice(&res_type.to_le_bytes()); // TYPE numeric ID
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes()); // NAME ordinal marker
    buf.extend_from_slice(&res_id.to_le_bytes()); // NAME numeric ID
    buf.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    buf.extend_from_slice(&mem_flags.to_le_bytes()); // MemoryFlags
    buf.extend_from_slice(&lang.to_le_bytes()); // LanguageId
    buf.extend_from_slice(&0u32.to_le_bytes()); // Version
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(data);
    buf.resize((buf.len() + 3) & !3, 0);
}

/// Builds a standard 32-bit Windows `.res` resource binary consumed natively by MSVC `link.exe`.
fn build_win32_res(icon_payloads: &[(u32, Vec<u8>)], group_payload: &[u8]) -> Vec<u8> {
    let mut res = Vec::new();
    // Required 32-byte empty header signature marking a 32-bit `.res` file
    push_res_entry(&mut res, 0, 0, 0, 0, &[]);
    // RT_ICON (type = 3), IDs 1..=N
    for (idx, (_, dib)) in icon_payloads.iter().enumerate() {
        push_res_entry(&mut res, 3, (idx + 1) as u16, 0x1010, 0x0409, dib);
    }
    // RT_GROUP_ICON (type = 14), ID 1
    push_res_entry(&mut res, 14, 1, 0x1030, 0x0409, group_payload);
    res
}

fn push_dir_header(buf: &mut Vec<u8>, id_entries: u16) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
    buf.extend_from_slice(&id_entries.to_le_bytes()); // NumberOfIdEntries
}

fn push_dir_entry(buf: &mut Vec<u8>, id: u32, offset: u32, is_subdir: bool) {
    buf.extend_from_slice(&id.to_le_bytes());
    let val = if is_subdir {
        offset | 0x8000_0000
    } else {
        offset
    };
    buf.extend_from_slice(&val.to_le_bytes());
}

/// Builds a Microsoft PE/COFF `.rsrc` section containing:
/// - Type 3 (`RT_ICON`): IDs `1..=N`, Language `0x0409`
/// - Type 14 (`RT_GROUP_ICON`): ID `1`, Language `0x0409`
fn build_rsrc_section(
    icon_payloads: &[(u32, Vec<u8>)],
    group_payload: &[u8],
) -> (Vec<u8>, Vec<u32>) {
    let n = icon_payloads.len();
    let total_items = n + 1; // N RT_ICON + 1 RT_GROUP_ICON

    // Precompute exact section-relative offsets of every table:
    // 1. Root directory (Type): 16 + 2 * 8 = 32 bytes
    let root_off = 0u32;
    let icon_type_dir_off = root_off + 32;
    // 2. RT_ICON Name/ID directory: 16 + n * 8
    let group_type_dir_off = icon_type_dir_off + 16 + (n as u32) * 8;
    // 3. RT_GROUP_ICON Name/ID directory: 16 + 1 * 8 = 24 bytes
    let lang_dirs_off = group_type_dir_off + 24;
    // 4. Language directories: total_items * (16 + 8) = total_items * 24 bytes
    let data_entries_off = lang_dirs_off + (total_items as u32) * 24;
    // 5. Data entries: total_items * 16 bytes
    let mut payload_cursor = data_entries_off + (total_items as u32) * 16;

    // Collect payload offsets (4-byte aligned)
    let mut payload_offsets = Vec::with_capacity(total_items);
    for (_, dib) in icon_payloads {
        payload_offsets.push((payload_cursor, dib.len() as u32));
        payload_cursor = (payload_cursor + dib.len() as u32 + 3) & !3;
    }
    payload_offsets.push((payload_cursor, group_payload.len() as u32));
    payload_cursor = (payload_cursor + group_payload.len() as u32 + 3) & !3;

    let mut sec = Vec::with_capacity(payload_cursor as usize);

    // 1. Root directory (Types sorted ascending: 3 = RT_ICON, 14 = RT_GROUP_ICON)
    push_dir_header(&mut sec, 2);
    push_dir_entry(&mut sec, 3, icon_type_dir_off, true);
    push_dir_entry(&mut sec, 14, group_type_dir_off, true);

    // 2. RT_ICON Name/ID directory (IDs 1..=N)
    debug_assert_eq!(sec.len() as u32, icon_type_dir_off);
    push_dir_header(&mut sec, n as u16);
    for i in 0..n {
        let lang_off = lang_dirs_off + (i as u32) * 24;
        push_dir_entry(&mut sec, (i + 1) as u32, lang_off, true);
    }

    // 3. RT_GROUP_ICON Name/ID directory (ID 1)
    debug_assert_eq!(sec.len() as u32, group_type_dir_off);
    push_dir_header(&mut sec, 1);
    let group_lang_off = lang_dirs_off + (n as u32) * 24;
    push_dir_entry(&mut sec, 1, group_lang_off, true);

    // 4. Language directories (0x0409 en-US) -> IMAGE_RESOURCE_DATA_ENTRY
    debug_assert_eq!(sec.len() as u32, lang_dirs_off);
    for i in 0..total_items {
        push_dir_header(&mut sec, 1);
        let de_off = data_entries_off + (i as u32) * 16;
        push_dir_entry(&mut sec, 0x0409, de_off, false);
    }

    // 5. IMAGE_RESOURCE_DATA_ENTRY records + record each OffsetToData relocation offset
    debug_assert_eq!(sec.len() as u32, data_entries_off);
    let mut reloc_offsets = Vec::with_capacity(total_items);
    for &(data_off, data_len) in &payload_offsets {
        reloc_offsets.push(sec.len() as u32);
        sec.extend_from_slice(&data_off.to_le_bytes()); // OffsetToData (relocated via ADDR32NB)
        sec.extend_from_slice(&data_len.to_le_bytes()); // Size
        sec.extend_from_slice(&0u32.to_le_bytes()); // CodePage
        sec.extend_from_slice(&0u32.to_le_bytes()); // Reserved
    }

    // 6. Payloads (4-byte aligned)
    for (_, dib) in icon_payloads {
        sec.extend_from_slice(dib);
        sec.resize((sec.len() + 3) & !3, 0);
    }
    sec.extend_from_slice(group_payload);
    sec.resize((sec.len() + 3) & !3, 0);

    debug_assert_eq!(sec.len() as u32, payload_cursor);
    (sec, reloc_offsets)
}

fn build_coff_rsrc_object(
    machine: u16,
    reloc_type: u16,
    rsrc_data: &[u8],
    reloc_offsets: &[u32],
) -> Vec<u8> {
    let raw_data_off = 20u32 + 40u32; // COFF header (20) + 1 section header (40)
    let raw_data_len = rsrc_data.len() as u32;
    let reloc_off = raw_data_off + raw_data_len;
    let num_relocs = reloc_offsets.len() as u16;
    let symtab_off = reloc_off + (reloc_offsets.len() as u32) * 10;

    let mut obj = Vec::with_capacity((symtab_off + 18 + 4) as usize);

    // COFF File Header (20 bytes)
    obj.extend_from_slice(&machine.to_le_bytes()); // Machine
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp (deterministic)
    obj.extend_from_slice(&symtab_off.to_le_bytes()); // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // Section Header ".rsrc" (40 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0"); // Name (8 bytes)
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    obj.extend_from_slice(&raw_data_len.to_le_bytes()); // SizeOfRawData
    obj.extend_from_slice(&raw_data_off.to_le_bytes()); // PointerToRawData
    obj.extend_from_slice(&reloc_off.to_le_bytes()); // PointerToRelocations
    obj.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    obj.extend_from_slice(&num_relocs.to_le_bytes()); // NumberOfRelocations
    obj.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ

    // Raw section data
    obj.extend_from_slice(rsrc_data);

    // Relocations (10 bytes each)
    for &va in reloc_offsets {
        obj.extend_from_slice(&va.to_le_bytes()); // VirtualAddress
        obj.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex (symbol 0 = .rsrc)
        obj.extend_from_slice(&reloc_type.to_le_bytes()); // Type (ADDR32NB)
    }

    // Symbol Table: 1 static section symbol for ".rsrc" (18 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0"); // Name
    obj.extend_from_slice(&0u32.to_le_bytes()); // Value
    obj.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    obj.extend_from_slice(&0u16.to_le_bytes()); // Type
    obj.push(3u8); // IMAGE_SYM_CLASS_STATIC
    obj.push(0u8); // NumberOfAuxSymbols

    // Empty String Table (4 bytes length = 4)
    obj.extend_from_slice(&4u32.to_le_bytes());

    obj
}
