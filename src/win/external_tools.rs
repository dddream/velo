use crate::fs::staged_output::StagedOutput;
use crate::win::{from_wide_null, to_wide_null};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_EXPAND_SZ, REG_SZ,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct SevenZipBin {
    pub path: PathBuf,
    pub is_gui: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ExternalTools {
    pub seven_zip: Option<SevenZipBin>,
    pub ffmpeg: Option<PathBuf>,
}

impl ExternalTools {
    pub fn detect() -> Self {
        Self {
            seven_zip: detect_7zip(),
            ffmpeg: detect_ffmpeg(),
        }
    }

    pub fn has_7zip(&self) -> bool {
        self.seven_zip.is_some()
    }

    pub fn has_ffmpeg(&self) -> bool {
        self.ffmpeg.is_some()
    }
}

fn read_reg_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let subkey_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    unsafe {
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut reg_type = 0u32;
        let mut byte_len = 0u32;
        let q1 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut byte_len,
        );
        if q1 != 0 || byte_len == 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2) + 1];
        let q2 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if q2 != 0 {
            return None;
        }
        let s = from_wide_null(&buf);
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        // Skip UNC shares in %PATH% so dead corporate VPN paths never hang startup
        if dir.to_string_lossy().starts_with(r"\\") {
            continue;
        }
        let cand = dir.join(exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn probe_7zip_dir(dir: &Path, allow_gui: bool) -> Option<SevenZipBin> {
    let gui = dir.join("7zG.exe");
    if allow_gui && gui.is_file() {
        return Some(SevenZipBin {
            path: gui,
            is_gui: true,
        });
    }
    let cli = dir.join("7z.exe");
    if cli.is_file() {
        return Some(SevenZipBin {
            path: cli,
            is_gui: false,
        });
    }
    None
}

/// Auto-detects installed 7-Zip (`7zG.exe` GUI preferred for password prompts & progress dialog,
/// falling back to `7z.exe`):
/// 1. Next to `velo.exe` (optional portable kit)
/// 2. Windows Registry (`HKLM`/`HKCU\SOFTWARE\7-Zip`)
/// 3. Standard install folders (`Program Files\7-Zip`, `Program Files (x86)\7-Zip`, Scoop)
/// 4. `%PATH%`
pub fn detect_7zip() -> Option<SevenZipBin> {
    find_7zip(true)
}

/// The archive viewer needs the CLI even when normal extraction uses 7zG.
pub(crate) fn detect_7zip_cli() -> Option<PathBuf> {
    find_7zip(false)
        .map(|bin| bin.path)
        .filter(|p| p.is_absolute())
}

fn find_7zip(allow_gui: bool) -> Option<SevenZipBin> {
    // 1. Portable next to velo.exe
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(found) = probe_7zip_dir(dir, allow_gui) {
                return Some(found);
            }
            if let Some(found) = probe_7zip_dir(&dir.join("7-Zip"), allow_gui) {
                return Some(found);
            }
        }
    }

    // 2. Windows Registry
    let reg_checks = [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\7-Zip", "Path64"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\7-Zip", "Path"),
        (HKEY_CURRENT_USER, r"SOFTWARE\7-Zip", "Path64"),
        (HKEY_CURRENT_USER, r"SOFTWARE\7-Zip", "Path"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\7-Zip", "Path"),
    ];
    for (hive, subkey, val) in reg_checks {
        if let Some(p) = read_reg_string(hive, subkey, val) {
            if let Some(found) = probe_7zip_dir(Path::new(p.trim()), allow_gui) {
                return Some(found);
            }
        }
    }

    // 3. Common install locations
    let mut dirs = vec![
        PathBuf::from(r"C:\Program Files\7-Zip"),
        PathBuf::from(r"C:\Program Files (x86)\7-Zip"),
    ];
    if let Ok(profile) = std::env::var("USERPROFILE") {
        dirs.push(PathBuf::from(&profile).join(r"scoop\apps\7zip\current"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Programs").join("7-Zip"));
    }
    for d in dirs {
        if let Some(found) = probe_7zip_dir(&d, allow_gui) {
            return Some(found);
        }
    }

    // 4. PATH
    if allow_gui {
        if let Some(p) = find_in_path("7zG.exe") {
            return Some(SevenZipBin {
                path: p,
                is_gui: true,
            });
        }
    }
    if let Some(p) = find_in_path("7z.exe") {
        return Some(SevenZipBin {
            path: p,
            is_gui: false,
        });
    }
    None
}

/// Auto-detects `ffmpeg.exe` without bloating `velo.exe`:
/// 1. Next to `velo.exe` (`velo_dir\ffmpeg.exe` or `velo_dir\ffmpeg\bin\ffmpeg.exe`)
/// 2. `%PATH%`
/// 3. Standard Windows locations (`C:\ffmpeg\bin\ffmpeg.exe`, `C:\ffmpeg\ffmpeg.exe`,
///    `Program Files\ffmpeg\bin\ffmpeg.exe`, WinGet Links, Scoop, Chocolatey)
pub fn detect_ffmpeg() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["ffmpeg.exe", r"ffmpeg\bin\ffmpeg.exe", r"bin\ffmpeg.exe"] {
                let cand = dir.join(rel);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }

    if let Some(p) = find_in_path("ffmpeg.exe") {
        return Some(p);
    }

    let mut candidates = vec![
        PathBuf::from(r"C:\ffmpeg\bin\ffmpeg.exe"),
        PathBuf::from(r"C:\ffmpeg\ffmpeg.exe"),
        PathBuf::from(r"C:\Program Files\ffmpeg\bin\ffmpeg.exe"),
        PathBuf::from(r"C:\Program Files (x86)\ffmpeg\bin\ffmpeg.exe"),
        PathBuf::from(r"C:\ProgramData\chocolatey\bin\ffmpeg.exe"),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(&local).join(r"Microsoft\WinGet\Links\ffmpeg.exe"));
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        candidates.push(PathBuf::from(&profile).join(r"scoop\shims\ffmpeg.exe"));
        candidates.push(PathBuf::from(&profile).join(r"scoop\apps\ffmpeg\current\bin\ffmpeg.exe"));
    }
    candidates.into_iter().find(|cand| cand.is_file())
}

pub fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_builtin_zip_path(path: &Path) -> bool {
    matches!(ext_lower(path).as_str(), "zip" | "cbz")
}

pub fn is_7zip_archive_path(path: &Path) -> bool {
    matches!(
        ext_lower(path).as_str(),
        "zip"
            | "cbz"
            | "7z"
            | "rar"
            | "cbr"
            | "tar"
            | "gz"
            | "tgz"
            | "xz"
            | "txz"
            | "bz2"
            | "tbz2"
            | "zst"
            | "lz4"
            | "iso"
            | "cab"
            | "wim"
            | "apk"
            | "jar"
            | "001"
    )
}

pub fn is_extractable_path(path: &Path, has_7zip: bool) -> bool {
    if has_7zip {
        is_7zip_archive_path(path)
    } else {
        is_builtin_zip_path(path)
    }
}

pub fn is_convertible_image_path(path: &Path) -> bool {
    matches!(
        ext_lower(path).as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "bmp"
            | "ico"
            | "tif"
            | "tiff"
            | "tga"
            | "gif"
            | "heic"
            | "heif"
            | "avif"
            | "dng"
            | "cr2"
            | "cr3"
            | "nef"
            | "arw"
            | "orf"
            | "rw2"
    )
}

pub fn is_convertible_video_path(path: &Path) -> bool {
    matches!(
        ext_lower(path).as_str(),
        "mp4"
            | "mkv"
            | "mov"
            | "avi"
            | "wmv"
            | "webm"
            | "m4v"
            | "flv"
            | "ts"
            | "m2ts"
            | "mpg"
            | "mpeg"
            | "3gp"
    )
}

/// Computes a clean folder name for "Extract to `<name>\`" (handles `.tar.gz`, `.7z.001`, `.zip`, etc.).
pub fn archive_extract_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("extracted");
    let low = name.to_ascii_lowercase();
    let candidate = [
        ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".7z.001", ".zip.001",
    ]
    .iter()
    .find_map(|compound| {
        if low.ends_with(compound) && name.len() > compound.len() {
            Some(name[..name.len() - compound.len()].to_string())
        } else {
            None
        }
    })
    .unwrap_or_else(|| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("extracted")
            .to_string()
    });
    let cleaned = candidate.trim().trim_end_matches('.');
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "extracted".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Formats `-o<dir>` safely for 7-Zip's command-line parser, avoiding trailing `\` escaping `"`
/// on drive roots (`C:\` -> `C:\.`) or directories with spaces.
fn format_7z_output_arg(dir: &Path) -> String {
    let mut s = dir.to_string_lossy().into_owned();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.ends_with('\\') {
        format!("-o{}.", s)
    } else {
        format!("-o{}", s)
    }
}

fn check_7zip_result(code: Option<i32>, operation: &str) -> Result<(), String> {
    match code {
        Some(0) => Ok(()),
        Some(1) => Err(format!(
            "7-Zip {operation}警告：部分項目可能未處理，請檢查檔案。"
        )),
        Some(255) => Err(format!("已取消{operation}")),
        _ => Err(format!("7-Zip {operation}失敗 (code {code:?})")),
    }
}

pub fn extract_with_7zip(
    bin: &SevenZipBin,
    archive: &Path,
    dest_dir: &Path,
    into_subdir: bool,
) -> Result<PathBuf, String> {
    let mut created_subdir = false;
    let target_dir = if into_subdir {
        let sub = dest_dir.join(archive_extract_stem(archive));
        if !sub.exists() {
            std::fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
            created_subdir = true;
        }
        sub
    } else {
        dest_dir.to_path_buf()
    };

    let mut cmd = Command::new(&bin.path);
    cmd.arg("x")
        .arg(archive)
        .arg(format_7z_output_arg(&target_dir));
    if !bin.is_gui {
        // Non-interactive CLI mode: auto-rename collisions, never block stdin on encrypted archives
        cmd.arg("-y")
            .arg("-p")
            .arg("-aou")
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
    }

    let result = cmd
        .status()
        .map_err(|e| format!("無法啟動 7-Zip: {e}"))
        .and_then(|status| check_7zip_result(status.code(), "解壓縮"));
    if created_subdir && result.is_err() {
        // Only an empty new directory can be removed. Keep partial results.
        let _ = std::fs::remove_dir(&target_dir);
    }
    result.map(|_| target_dir)
}

pub fn compress_with_7zip(
    bin: &SevenZipBin,
    sources: &[PathBuf],
    dest_dir: &Path,
    as_7z: bool,
) -> Result<PathBuf, String> {
    if sources.is_empty() {
        return Err("未選取任何檔案".to_string());
    }
    let ext = if as_7z { "7z" } else { "zip" };
    let stem = if sources.len() == 1 {
        sources[0]
            .file_stem()
            .or_else(|| sources[0].file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("archive")
            .to_string()
    } else {
        dest_dir
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("archive")
            .to_string()
    };
    let raw_out = dest_dir.join(format!("{}.{}", stem, ext));
    let stage = StagedOutput::for_tool(&raw_out)?;

    // Spill large selections (> 12 KB command line) into a UTF-8 @listfile to avoid
    // Win32 CreateProcessW's 32,767-character command line limit.
    let total_arg_chars: usize = sources.iter().map(|p| p.as_os_str().len() + 3).sum();
    let mut temp_listfile = None;

    let mut cmd = Command::new(&bin.path);
    cmd.arg("a")
        .arg(if as_7z { "-t7z" } else { "-tzip" })
        .arg(stage.path());
    if total_arg_chars > 12_000 {
        let (list, mut file) = StagedOutput::create(&std::env::temp_dir().join("velo-list.txt"))?;
        for src in sources {
            let name = src.to_str().ok_or("無效的來源檔名")?;
            writeln!(file, "{name}").map_err(|e| format!("建立清單檔失敗: {e}"))?;
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        cmd.arg("-scsUTF-8")
            .arg(format!("@{}", list.path().to_string_lossy()));
        temp_listfile = Some(list);
    } else {
        for src in sources {
            cmd.arg(src);
        }
    }
    if !bin.is_gui {
        cmd.arg("-y")
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
    }

    let status = cmd.status().map_err(|e| format!("無法啟動 7-Zip: {e}"))?;
    drop(temp_listfile);
    check_7zip_result(status.code(), "壓縮")?;
    stage.publish(&raw_out, true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoTargetFormat {
    Mp4,
    Mp4Hevc,
    Mkv,
    Mov,
    Webm,
    Avi,
    Gif,
    Mp3,
    Wav,
    M4a,
}

impl VideoTargetFormat {
    pub const ALL: [VideoTargetFormat; 10] = [
        Self::Mp4,
        Self::Mp4Hevc,
        Self::Mkv,
        Self::Mov,
        Self::Webm,
        Self::Avi,
        Self::Gif,
        Self::Mp3,
        Self::Wav,
        Self::M4a,
    ];

    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 | Self::Mp4Hevc => "mp4",
            Self::Mkv => "mkv",
            Self::Mov => "mov",
            Self::Webm => "webm",
            Self::Avi => "avi",
            Self::Gif => "gif",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::M4a => "m4a",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (H.264)",
            Self::Mp4Hevc => "MP4 (H.265)",
            Self::Mkv => "MKV",
            Self::Mov => "MOV",
            Self::Webm => "WebM (VP9)",
            Self::Avi => "AVI",
            Self::Gif => "GIF",
            Self::Mp3 => "MP3 (Audio)",
            Self::Wav => "WAV (Lossless)",
            Self::M4a => "M4A (AAC)",
        }
    }

    pub fn is_audio_only(self) -> bool {
        matches!(self, Self::Mp3 | Self::Wav | Self::M4a)
    }

    pub fn supports_fast_remux(self) -> bool {
        matches!(self, Self::Mp4 | Self::Mkv | Self::Mov)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMaxHeight {
    Original,
    P2160,
    P1080,
    P720,
    P480,
    P360,
}

impl VideoMaxHeight {
    pub fn pixels(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P2160 => Some(2160),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
            Self::P360 => Some(360),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoFps {
    Original,
    Fps60,
    Fps30,
    Fps24,
    Fps15,
}

impl VideoFps {
    pub fn value(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::Fps60 => Some(60),
            Self::Fps30 => Some(30),
            Self::Fps24 => Some(24),
            Self::Fps15 => Some(15),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoQuality {
    Ultra,
    High,
    Balanced,
    Compact,
    Tiny,
}

impl VideoQuality {
    pub fn h264_crf(self) -> &'static str {
        match self {
            Self::Ultra => "15",
            Self::High => "18",
            Self::Balanced => "23",
            Self::Compact => "28",
            Self::Tiny => "33",
        }
    }

    pub fn hevc_crf(self) -> &'static str {
        match self {
            Self::Ultra => "19",
            Self::High => "22",
            Self::Balanced => "27",
            Self::Compact => "32",
            Self::Tiny => "36",
        }
    }

    pub fn vp9_crf(self) -> &'static str {
        match self {
            Self::Ultra => "20",
            Self::High => "24",
            Self::Balanced => "31",
            Self::Compact => "36",
            Self::Tiny => "42",
        }
    }

    pub fn avi_qscale(self) -> &'static str {
        match self {
            Self::Ultra => "2",
            Self::High => "3",
            Self::Balanced => "5",
            Self::Compact => "8",
            Self::Tiny => "12",
        }
    }
}

#[derive(Debug, Clone)]
pub struct VideoConvertOptions {
    pub format: VideoTargetFormat,
    pub max_h: VideoMaxHeight,
    pub fps: VideoFps,
    pub quality: VideoQuality,
    pub mute_audio: bool,
    pub fast_remux: bool,
    pub trim_start: String,
    pub trim_end: String,
    pub into_subfolder: bool,
}

impl Default for VideoConvertOptions {
    fn default() -> Self {
        Self {
            format: VideoTargetFormat::Mp4,
            max_h: VideoMaxHeight::Original,
            fps: VideoFps::Original,
            quality: VideoQuality::Balanced,
            mute_audio: false,
            fast_remux: false,
            trim_start: String::new(),
            trim_end: String::new(),
            into_subfolder: false,
        }
    }
}

pub fn build_ffmpeg_video_args(src: &Path, dst: &Path, opts: &VideoConvertOptions) -> Vec<String> {
    let mut args = vec![
        "-n".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
    ];

    let start = opts.trim_start.trim();
    if !start.is_empty() {
        args.push("-ss".to_string());
        args.push(start.to_string());
    }
    let end = opts.trim_end.trim();
    if !end.is_empty() {
        args.push("-to".to_string());
        args.push(end.to_string());
    }

    args.push("-i".to_string());
    args.push(src.to_string_lossy().into_owned());

    // Instant lossless container remux (no video/audio re-encode!) when requested & compatible
    let can_remux = opts.fast_remux
        && opts.format.supports_fast_remux()
        && opts.max_h == VideoMaxHeight::Original
        && opts.fps == VideoFps::Original;
    if can_remux {
        args.extend(["-c:v".to_string(), "copy".to_string()]);
        if opts.mute_audio {
            args.push("-an".to_string());
        } else {
            args.extend(["-c:a".to_string(), "copy".to_string()]);
        }
        if opts.format == VideoTargetFormat::Mp4 {
            args.extend(["-movflags".to_string(), "+faststart".to_string()]);
        }
        args.push(dst.to_string_lossy().into_owned());
        return args;
    }

    let push_scale_and_fps = |args: &mut Vec<String>| {
        if let Some(h) = opts.max_h.pixels() {
            args.push("-vf".to_string());
            args.push(format!("scale=-2:'min({},ih)'", h));
        }
        if let Some(fps) = opts.fps.value() {
            args.push("-r".to_string());
            args.push(fps.to_string());
        }
    };

    let push_audio_aac = |args: &mut Vec<String>| {
        if opts.mute_audio {
            args.push("-an".to_string());
        } else {
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-b:a".to_string(),
                "192k".to_string(),
            ]);
        }
    };

    match opts.format {
        VideoTargetFormat::Mp4 | VideoTargetFormat::Mov => {
            push_scale_and_fps(&mut args);
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "medium".to_string(),
                "-crf".to_string(),
                opts.quality.h264_crf().to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
            push_audio_aac(&mut args);
            if opts.format == VideoTargetFormat::Mp4 {
                args.extend(["-movflags".to_string(), "+faststart".to_string()]);
            }
        }
        VideoTargetFormat::Mp4Hevc => {
            push_scale_and_fps(&mut args);
            args.extend([
                "-c:v".to_string(),
                "libx265".to_string(),
                "-tag:v".to_string(),
                "hvc1".to_string(),
                "-preset".to_string(),
                "medium".to_string(),
                "-crf".to_string(),
                opts.quality.hevc_crf().to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
            push_audio_aac(&mut args);
            args.extend(["-movflags".to_string(), "+faststart".to_string()]);
        }
        VideoTargetFormat::Mkv => {
            push_scale_and_fps(&mut args);
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "medium".to_string(),
                "-crf".to_string(),
                opts.quality.h264_crf().to_string(),
            ]);
            push_audio_aac(&mut args);
        }
        VideoTargetFormat::Webm => {
            push_scale_and_fps(&mut args);
            args.extend([
                "-c:v".to_string(),
                "libvpx-vp9".to_string(),
                "-crf".to_string(),
                opts.quality.vp9_crf().to_string(),
                "-b:v".to_string(),
                "0".to_string(),
            ]);
            if opts.mute_audio {
                args.push("-an".to_string());
            } else {
                args.extend(["-c:a".to_string(), "libopus".to_string()]);
            }
        }
        VideoTargetFormat::Avi => {
            push_scale_and_fps(&mut args);
            args.extend([
                "-c:v".to_string(),
                "mpeg4".to_string(),
                "-q:v".to_string(),
                opts.quality.avi_qscale().to_string(),
            ]);
            if opts.mute_audio {
                args.push("-an".to_string());
            } else {
                args.extend([
                    "-c:a".to_string(),
                    "libmp3lame".to_string(),
                    "-q:a".to_string(),
                    "3".to_string(),
                ]);
            }
        }
        VideoTargetFormat::Gif => {
            let max_w = match opts.max_h {
                VideoMaxHeight::P360 => 360,
                VideoMaxHeight::P480 => 480,
                VideoMaxHeight::P720 => 640,
                VideoMaxHeight::P1080 | VideoMaxHeight::P2160 | VideoMaxHeight::Original => 720,
            };
            let gif_fps = opts.fps.value().unwrap_or(15).clamp(5, 30);
            args.extend([
                "-vf".to_string(),
                format!(
                    "fps={},scale='min({},iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse",
                    gif_fps, max_w
                ),
            ]);
        }
        VideoTargetFormat::Mp3 => {
            args.extend([
                "-vn".to_string(),
                "-c:a".to_string(),
                "libmp3lame".to_string(),
                "-q:a".to_string(),
                "2".to_string(),
            ]);
        }
        VideoTargetFormat::Wav => {
            args.extend([
                "-vn".to_string(),
                "-c:a".to_string(),
                "pcm_s16le".to_string(),
            ]);
        }
        VideoTargetFormat::M4a => {
            args.extend([
                "-vn".to_string(),
                "-c:a".to_string(),
                "aac".to_string(),
                "-b:a".to_string(),
                "256k".to_string(),
            ]);
        }
    }

    args.push(dst.to_string_lossy().into_owned());
    args
}

pub fn convert_video_with_ffmpeg(
    ffmpeg: &Path,
    src: &Path,
    dest_dir: &Path,
    opts: &VideoConvertOptions,
) -> Result<PathBuf, String> {
    let out_dir = if opts.into_subfolder {
        let sub = dest_dir.join("converted");
        std::fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
        sub
    } else {
        dest_dir.to_path_buf()
    };

    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
    let tag = if opts.format == VideoTargetFormat::Mp4Hevc {
        "_hevc"
    } else {
        ""
    };
    let raw_dst = out_dir.join(format!("{}{}.{}", stem, tag, opts.format.ext()));
    let stage = StagedOutput::for_tool(&raw_dst)?;
    let args = build_ffmpeg_video_args(src, stage.path(), opts);
    let output = Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("無法執行 ffmpeg: {}", e))?;

    if output.status.success() {
        stage.publish(&raw_dst, true)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let brief = stderr
            .lines()
            .last()
            .unwrap_or("FFmpeg 轉檔失敗")
            .to_string();
        Err(brief)
    }
}

pub fn encode_png_to_webp_with_ffmpeg(
    ffmpeg: &Path,
    src_png: &Path,
    dst_webp: &Path,
    quality: u8,
) -> Result<(), String> {
    let q = quality.clamp(10, 100);
    let output = Command::new(ffmpeg)
        .args(["-n", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(src_png)
        .args(["-c:v", "libwebp", "-quality", &q.to_string()])
        .arg(dst_webp)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("無法執行 ffmpeg: {}", e))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(stderr.lines().last().unwrap_or("WebP 編碼失敗").to_string())
    }
}

pub fn encode_png_to_avif_with_ffmpeg(
    ffmpeg: &Path,
    src_png: &Path,
    dst_avif: &Path,
    quality: u8,
) -> Result<(), String> {
    // Map quality 40..100 -> AV1 CRF 42..12
    let q = quality.clamp(40, 100) as i32;
    let crf = (42 - ((q - 40) * 30 / 60)).clamp(10, 48);
    let output = Command::new(ffmpeg)
        .args(["-n", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(src_png)
        .args([
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
            "-crf",
            &crf.to_string(),
            "-b:v",
            "0",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(dst_avif)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("無法執行 ffmpeg: {}", e))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let reason = stderr.lines().next().unwrap_or("AVIF encoding failed");
        Err(format!("AVIF requires FFmpeg with the AVIF muxer and libaom-av1 still-picture support. {reason}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // Opt in only on a workstation with these trusted command-line tools.
    // Do not locate binaries via the working directory, the GUI or PATH.
    #[test]
    #[ignore = "requires the installed 7-Zip CLI"]
    fn installed_7zip_round_trip_without_overwrite() {
        use crate::fs::archive::{compress_paths_to_zip, extract_zip_to};
        let bin = SevenZipBin {
            path: PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"),
            is_gui: false,
        };
        let dir = std::env::temp_dir().join(format!("velo-7zip-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("筆記.txt");
        let zip = dir.join("筆記.zip");
        let first = "Original contents\n".repeat(10_000);
        let second = "Updated contents\n".repeat(10_000);
        fs::write(&src, &first).unwrap();
        compress_paths_to_zip(std::slice::from_ref(&src), &zip).unwrap();
        let zip_bytes = fs::read(&zip).unwrap();
        fs::write(&src, &second).unwrap();

        // 7-Zip cannot update an existing ZIP, even when stems match.
        let second_zip = compress_with_7zip(&bin, std::slice::from_ref(&src), &dir, false).unwrap();
        assert_eq!(second_zip, dir.join("筆記 (1).zip"));
        assert_eq!(fs::read(&zip).unwrap(), zip_bytes);
        let output = dir.join("unzipped");
        assert_eq!(extract_zip_to(&second_zip, &output).unwrap(), 1);
        assert_eq!(fs::read_to_string(output.join("筆記.txt")).unwrap(), second);

        // 7-Zip reads Velo's ZIP and preserves the file already in place.
        extract_with_7zip(&bin, &zip, &dir, false).unwrap();
        assert_eq!(fs::read_to_string(&src).unwrap(), second);
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|e| {
            let path = e.path();
            path != src
                && path.extension().is_some_and(|ext| ext == "txt")
                && fs::read_to_string(path).unwrap() == first
        }));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires installed FFmpeg with libx264, libwebp and libaom-av1"]
    fn installed_ffmpeg_stages_video_and_images_and_rejects_failed_jobs() {
        use crate::fs::media_convert::{
            convert_and_resize_image, ImageConvertOptions, ImageTargetFormat,
        };
        let binary = std::env::var_os("VELO_TEST_FFMPEG")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ffmpeg\bin\ffmpeg.exe"));
        assert!(binary.is_absolute());
        let ff = binary.as_path();
        let muxers = Command::new(ff)
            .args(["-hide_banner", "-muxers"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(muxers.status.success());
        let avif = String::from_utf8_lossy(&muxers.stdout)
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some("avif"));
        let dir = std::env::temp_dir().join(format!("velo-ffmpeg-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let video = dir.join("sample.mp4");
        let status = Command::new(ff)
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-n",
                "-f",
                "lavfi",
                "-i",
                "color=red:size=16x16:duration=0.25",
                "-c:v",
                "libx264",
            ])
            .arg(&video)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap();
        assert!(status.success());
        let verify = |path: &Path| {
            let status = Command::new(ff)
                .args(["-nostdin", "-loglevel", "error", "-xerror", "-i"])
                .arg(path)
                .args(["-f", "null", "-"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .unwrap();
            assert!(status.success(), "Cannot decode {}", path.display());
        };
        let bytes = fs::read(&video).unwrap();
        let result =
            convert_video_with_ffmpeg(ff, &video, &dir, &VideoConvertOptions::default()).unwrap();
        assert_eq!(result, dir.join("sample (1).mp4"));
        assert_eq!(bytes, fs::read(&video).unwrap());
        verify(&result);
        let png = dir.join("picture.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([255u8, 0, 0, 255]))
            .save(&png)
            .unwrap();
        for format in [ImageTargetFormat::Webp, ImageTargetFormat::Avif] {
            let opts = ImageConvertOptions {
                format,
                ..Default::default()
            };
            let result = convert_and_resize_image(&png, &dir, opts, Some(ff));
            if format == ImageTargetFormat::Avif && !avif {
                assert!(result.unwrap_err().contains("AVIF muxer"));
                assert!(!dir.join("picture.avif").exists());
            } else {
                verify(&result.unwrap());
            }
        }
        let invalid = dir.join("broken.mp4");
        fs::write(&invalid, b"not a video").unwrap();
        assert!(
            convert_video_with_ffmpeg(ff, &invalid, &dir, &VideoConvertOptions::default()).is_err()
        );
        assert_eq!(fs::read(&invalid).unwrap(), b"not a video");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 5 + usize::from(avif));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn seven_zip_warnings_and_cancellation_are_not_success() {
        assert!(check_7zip_result(Some(0), "壓縮").is_ok());
        assert!(check_7zip_result(Some(1), "解壓縮")
            .unwrap_err()
            .contains("警告"));
        assert!(check_7zip_result(Some(255), "壓縮")
            .unwrap_err()
            .contains("取消"));
        assert!(check_7zip_result(Some(2), "壓縮").is_err());
    }

    #[test]
    fn test_archive_stem_and_extension_classifiers() {
        assert_eq!(archive_extract_stem(Path::new("photos.zip")), "photos");
        assert_eq!(archive_extract_stem(Path::new("backup.tar.gz")), "backup");
        assert_eq!(archive_extract_stem(Path::new("parts.7z.001")), "parts");
        assert!(is_extractable_path(Path::new("a.zip"), false));
        assert!(!is_extractable_path(Path::new("a.rar"), false));
        assert!(is_extractable_path(Path::new("a.rar"), true));
        assert!(is_extractable_path(Path::new("a.7z"), true));
        assert!(is_convertible_image_path(Path::new("IMG_001.HEIC")));
        assert!(is_convertible_image_path(Path::new("pic.webp")));
        assert!(is_convertible_video_path(Path::new("clip.MKV")));
    }

    #[test]
    fn test_build_ffmpeg_video_args_presets() {
        let args = build_ffmpeg_video_args(
            Path::new(r"C:\v\in.mkv"),
            Path::new(r"C:\v\out.mp4"),
            &VideoConvertOptions {
                format: VideoTargetFormat::Mp4,
                max_h: VideoMaxHeight::P720,
                fps: VideoFps::Fps30,
                quality: VideoQuality::Balanced,
                mute_audio: true,
                fast_remux: false,
                trim_start: "00:05".to_string(),
                trim_end: "00:30".to_string(),
                into_subfolder: false,
            },
        );
        assert!(args.iter().any(|a| a == "libx264"));
        assert!(args.iter().any(|a| a == "+faststart"));
        assert!(args.iter().any(|a| a.contains("min(720,ih)")));
        assert!(args.iter().any(|a| a == "-an"));
        assert!(args.iter().any(|a| a == "00:05"));

        let remux = build_ffmpeg_video_args(
            Path::new(r"C:\v\in.mkv"),
            Path::new(r"C:\v\out.mp4"),
            &VideoConvertOptions {
                format: VideoTargetFormat::Mp4,
                fast_remux: true,
                ..Default::default()
            },
        );
        assert!(remux.iter().any(|a| a == "copy"));

        let hevc = build_ffmpeg_video_args(
            Path::new(r"C:\v\in.mov"),
            Path::new(r"C:\v\out_hevc.mp4"),
            &VideoConvertOptions {
                format: VideoTargetFormat::Mp4Hevc,
                ..Default::default()
            },
        );
        assert!(hevc.iter().any(|a| a == "libx265"));

        let mp3_args = build_ffmpeg_video_args(
            Path::new(r"C:\v\in.mp4"),
            Path::new(r"C:\v\out.mp3"),
            &VideoConvertOptions {
                format: VideoTargetFormat::Mp3,
                ..Default::default()
            },
        );
        assert!(mp3_args.iter().any(|a| a == "-vn"));
        assert!(mp3_args.iter().any(|a| a == "libmp3lame"));
    }
}
