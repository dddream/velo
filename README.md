# Velo — Ultra-Fast Single-File Portable Windows File Manager

<p align="center">
  <strong>A blazing-fast, zero-bloat Windows file manager built in Rust &amp; egui — ships as a single ~7.4 MB portable <code>.exe</code> with zero external DLLs.</strong>
</p>

<p align="center">
  <a href="#english"><strong>English</strong></a> ·
  <a href="#繁體中文"><strong>繁體中文</strong></a> ·
  <a href="CHANGELOG.md"><strong>Changelog / 版本紀錄</strong></a>
</p>

---

<a id="english"></a>

## English

### Why Velo?

Windows File Explorer is notoriously sluggish on large directories, prone to third-party Shell extension freezes, and lacks modern keyboard-driven power workflows. **Velo** solves this from first principles:

- **Single Portable Executable (~7.5 MB)** — Zero installers, zero third-party DLLs, zero mandatory registry changes. Settings persist atomically to a portable `velo.toml` right next to `velo.exe`.
- **Native Win32 I/O Speed** — Batched async directory scanning via `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`), 2-stage instant drive enumeration (offline NAS/VPN never blocks local drives), overlapped `ReadDirectoryChangesW` live file watching, off-thread sorting/filtering, Yazi-style LRU `DirCache` with 120 ms lookahead preloading, and O(1) NTFS `$Recycle.Bin` + multi-threaded Fast Delete.
- **Zero Explorer Shell Extension Freezes** — Custom GPU-rendered vector icons, strictly isolated background thumbnail workers, and a fixed-height top progress strip (zero layout shift) keep the UI responsive at all times.

### Key Features

#### Browsing, Views & Thumbnails
- **4 Virtualized View Modes (`Ctrl+1`–`Ctrl+4` & `Ctrl+Wheel`)**: Details, Compact Multi-Column List, Medium Thumbnails, and Large Thumbnails — with **per-folder view memory** (e.g. photo/comic folders stay on Large Thumbnails while code folders stay on Details).
- **Dual-Pool Async Thumbnail Engine**:
  - **Images**: Pure-Rust SIMD decoding (`JPG`, `PNG`, `BMP`, `ICO`, `TIFF`, `TGA`) with **JPEG EXIF auto-orientation** + native Windows WIC decoding for **iPhone `HEIC`/`HEIF`**, **`WebP`**, **`AVIF`**, **`GIF`**, and camera **RAW** (`DNG`, `CR2`, `CR3`, `NEF`, `ARW`, etc.).
  - **Built-In Pure-Rust 3D Model Studio Renderer**: Z-buffer shaded 3D thumbnails for `.stl` (binary & ASCII, auto Z-up correction), `.obj`, `.ply`, and `.glb` — works offline with zero external 3D apps installed.
  - **Isolated Video & OS Media Thumbnails**: Dedicated STA background workers extract keyframes for `.mp4`, `.mkv`, `.mov`, `.avi`, `.wmv`, `.webm`, `.m4v`, `.flv`, `.m2ts`, plus `.fbx`, `.3mf`, `.blend`, `.gltf`, and `.pdf` without ever blocking photo or UI threads.
- **Spacebar Quick Look (`Space`)**: Instant lightbox preview for images/comics (`←`/`→` zero-latency flipping with next-image preload, wheel zoom & drag pan), **interactive 360° mouse-drag 3D model orbit**, and scrollable text/code preview.
- **Tabs & Custom Tab Names**: Multi-tab browsing (`Ctrl+T` / `Ctrl+W`, `Alt+1`–`4` jump), plus double-click or right-click any tab to set a custom title.
- **Omnibar with `Tab` Autocomplete (`Ctrl+L`)**: Breadcrumb bar + PowerShell-style `Tab` / `Shift+Tab` folder completion + `> Command` and `/ Search` prefixes.
- **Quick Drive Switcher (`Alt+D` / `Alt+F1`)**: Press a drive letter (`C`, `D`, `Z`) to jump immediately (`Shift+Letter` opens in a new tab).

#### Power Tools & Productivity
- **Bidirectional Drag & Drop (Outlook, Explorer & More)**: Drag files/emails/attachments **into** Velo from Classic Outlook (`CFSTR_FILEDESCRIPTORW` / `FILECONTENTS` / `IStream` / `IStorage`), Windows Explorer, and browsers — and drag files **out of** Velo directly into Outlook, Windows Explorer (`SHDoDragDrop` + `IShellItemArray`), and other apps.
- **Right-Drag Action Menu & Rubber-Band Marquee Multi-Select**: Drag with the **right mouse button** onto any folder or pane for an Explorer-style menu (`Copy Here`, `Move Here`, `Extract Here`, `Extract to Folder`); click-drag on empty space (with edge auto-scroll) to marquee-select multiple items in Details, List, and Thumbnail views.
- **7-Zip Auto-Detection + Built-In Pure-Rust ZIP**: Built-in UTF-8 ZIP compressor/extractor (with strict ZIP-Slip, ADS, reserved-name, and decompression-bomb guards), plus automatic detection of system/portable `7z.exe` for `.7z`, `.rar`, `.tar`, `.gz`, `.xz`, `.iso`, `.cab`, and `.zst` archives.
- **Built-In Image Converter/Resizer & FFmpeg Video Converter**:
  - **Images (Zero External Tools Required)**: Convert & batch-resize to `JPG`, `PNG`, `BMP`, `ICO`, `TIFF` (plus `WebP`/`AVIF` when `ffmpeg.exe` is present) from `HEIC`/`WebP`/`RAW`/standard photos — with aspect-ratio resize presets, 90°/180°/270° rotation, H/V flip, grayscale, transparent alpha-fill background, `converted\` subfolder output, and optional recycle-originals.
  - **Video (Auto-Detected `ffmpeg.exe`)**: Convert to `MP4 (H.264)`, `MP4 (H.265/HEVC)`, `MKV`, `WebM (VP9)`, `MOV`, `GIF`, or extract `MP3` / `M4A` / `WAV` audio — with quality tiers, max resolution, FPS cap, mute, lossless fast remux (`-c copy`), and time trimming.
- **System Tray, Global Summon Hotkey & Default File Manager Mode**: Click `X` to tuck Velo into the Windows System Tray (right-click tray icon → **Quit Velo** to fully exit; toggleable in Settings), configure a system-wide hotkey (`Alt+Shift+E`, `Ctrl+Alt+E`, etc.) to summon Velo from any app with single-instance IPC, plus an optional per-user (no Admin required) 1-click toggle in Settings (`Ctrl+,`) to set Velo as Windows' default folder handler — with 1-click restore to Explorer anytime.
- **Dual-Pane (`F3`) & Live Folder Diff (`Ctrl+D`)**: Side-by-side folder comparison (Only Here / Newer / Older / Size Diff) with 1-click L→R and R→L sync.
- **Whale Space Analyzer (`Ctrl+Shift+W`)**: Persistent parallel folder size calculation sorted largest-first with proportional heat bars (stays active across folder navigation until toggled off).
- **3-Stage Duplicate File Finder (`Ctrl+Shift+F`)**: Size grouping → parallel 4 KB head+tail hash → full SHA-256, with auto-selection of redundant copies and safe Recycle Bin cleanup.
- **File Shelf (`Alt+S`)**: Cross-folder staging tray ("shopping cart") to collect files across multiple folders and copy, move, or recycle them in one batch.
- **File Inspector (`Alt+I`)**: Collapsible right panel with metadata, Color Tags, async text preview, and on-demand pure-Rust SHA-256 checksum.
- **Batch Rename**: Regex / find-replace / numbering with cached live collision preview and lossless 2-phase cycle-swap execution.
- **Windows Essentials**: **BitLocker USB detection & 1-click native unlock** (auto-detects USB plug/unplug via `WM_DEVICECHANGE` and auto-opens once unlocked, zero Admin needed), `Open With…` picker, USB **Safely Eject** & Drive Properties in sidebar, `Alt+Enter` native Properties, Run as Administrator, PowerShell (`Ctrl+\``) & CMD (`Ctrl+Shift+\``) launchers, Undo/Redo stack (`Ctrl+Z` / `Ctrl+Y`), and `.git/HEAD` branch badge.

#### Appearance & Localization
- **6 Curated Themes**: Velo Dark, Catppuccin Mocha, Tokyo Night, Nord, One Dark, and Clean Light (synced with native Windows dark/light title bar).
- **4 Live Languages (`Ctrl+,`)**: English, 繁體中文, 简体中文, and 日本語.
- **Built-In Visual Hotkey Cheat Sheet (`Shift + /` or `?`)**: GPU-rendered 2×2 infographic with diagrams in your active language and theme.

### Keyboard Shortcuts

| Category | Shortcut | Action |
| :--- | :--- | :--- |
| **Navigation** | `Alt + ← / → / ↑` | Back / Forward / Parent Folder |
| | `Alt + D` or `Alt + F1` | Quick Drive Switcher (then press `C`, `D`, `Z`…) |
| | `Ctrl + L` | Focus Omnibar (`Tab` folder autocomplete, `>` cmd, `/` search) |
| | `Ctrl + T` / `Ctrl + W` | New Tab / Close Tab |
| | `Alt + 1`–`4` | Jump to Tab 1–4 |
| **Views & Preview** | `Ctrl + 1`–`4` | Details / Compact List / Medium Thumbs / Large Thumbs |
| | `Ctrl + Wheel` | Zoom smoothly across View Modes |
| | `Space` | Quick Look (Images `←`/`→`, 3D Drag Orbit, Text) |
| **File Operations** | `Ctrl + C / X / V` | Copy / Cut / Paste (background queue) |
| | `F2` | Inline Rename |
| | `Del` / `Shift + Del` | Fast Recycle Bin / Permanent Multi-Thread Wipe |
| | `Ctrl + Z` / `Ctrl + Y` | Undo / Redo |
| | `Ctrl + Shift + N` / `Ctrl + Alt + N` | New Folder / New File |
| | `Alt + Enter` | Windows Native Properties Dialog |
| | `Ctrl + \`` / `Ctrl + Shift + \`` | Open PowerShell / CMD in Current Folder (`Alt+T` alias) |
| **Search & Tools** | `A–Z` (just type) | Instant Live Fuzzy Filter (`Esc` to clear) |
| | `Ctrl + F` | Multi-Threaded Recursive Search |
| | `Ctrl + Shift + F` | 3-Stage Duplicate File Finder |
| | `Ctrl + K` | Command Palette & Frecency Jump |
| | `F3` / `Tab` | Toggle Dual-Pane / Switch Active Pane |
| | `Ctrl + D` | Dual-Pane Folder Diff |
| | `Alt + S` | File Shelf (Add Selected / Toggle Tray) |
| | `Alt + I` | Toggle File Inspector Panel |
| | `Ctrl + Shift + W` | Whale Space Analyzer Mode |
| | `Ctrl + H` | Toggle Hidden & System Files |
| | `Ctrl + ,` | Settings (Language, Theme, Defaults) |
| | `Shift + /` (`?`) | Visual Hotkey Cheat Sheet Overlay |

### File operation safeguards

- F2 refuses an existing name. When extracting a ZIP, Velo keeps both files if names collide. If a later entry fails, files already extracted remain available.
- The built-in ZIP engine streams data. It supports up to 1 GiB per entry, 65,534 entries, and less than 4 GiB each for the archive and total expanded data. Use 7-Zip for larger archives or ZIP64.
- Folder comparison checks the current level. A pair of folders with the same name is marked as unexamined. Wait for both scans to finish before syncing.
- Undo supports same-volume moves, including automatic renaming and folder merges. Overwriting a file or moving by copying and deleting clears earlier undo history. Keep a backup before these operations.
- Duplicate cleanup keeps at least one file per group. Velo checks SHA-256 again before recycling the selected copies.
- WebP export requires FFmpeg with libwebp. AVIF requires the AVIF muxer and libaom-av1 with still-picture support.

### Download & Verification

Grab the standalone portable `velo.exe` from the [GitHub Releases](https://github.com/dddream/velo/releases) page — double-click and run, no installation required.

Official CI releases include `SHA256SUMS.txt` and a cryptographic GitHub Build Provenance Attestation (see [SECURITY.md](SECURITY.md)):

```powershell
gh attestation verify velo.exe --owner dddream
Get-FileHash velo.exe -Algorithm SHA256
```

### Build from Source

Use Rust 1.88 or later on Windows. CI uses `x86_64-pc-windows-msvc` with the Visual C++ build tools. A GNU toolchain with LLD and an import library tool also works.

```powershell
git clone https://github.com/dddream/velo.git
cd velo
cargo test --locked
cargo build --release --locked
```

The standalone binary is emitted at `target\release\velo.exe`.

### Architecture

```text
src/
├── main.rs          # DPI awareness, portable config bootstrap, eframe entry
├── app.rs           # Main VeloApp loop, keyboard/mouse dispatch, background polling
├── config.rs        # Portable TOML persistence (tabs, per-folder views, frecency, tags)
├── i18n.rs          # Zero-allocation 4-language string tables (EN, ZH-TW, ZH-CN, JA)
├── model.rs         # Core FileEntry, ViewMode, SortSpec, DriveInfo, FileKind
├── fs/              # Core async I/O & processing engines
│   ├── scanner.rs   # Win32 FindFirstFileExW batched scanner
│   ├── watcher.rs   # Overlapped ReadDirectoryChangesW live watcher
│   ├── ops.rs       # Background copy/move/recycle/fast-delete queue
│   ├── thumbnails.rs# Dual-pool LRU thumbnail cache (fast image/3D + isolated media)
│   ├── model3d.rs   # Pure-Rust STL/OBJ/PLY/GLB parser & Z-buffer studio renderer
│   ├── exif.rs      # Pure-Rust JPEG EXIF orientation reader
│   ├── archive.rs   # Pure-Rust UTF-8 ZIP compressor & hardened extractor
│   ├── media_convert.rs # Built-in image converter/resizer (Rust + WIC + optional FFmpeg)
│   ├── dedup.rs     # 3-stage parallel duplicate file finder (Size -> 4KB -> SHA-256)
│   ├── diff.rs      # Dual-pane folder diff & sync classifier
│   ├── dir_cache.rs # Yazi-inspired LRU directory cache & lookahead preload
│   ├── dir_size.rs  # Parallel recursive folder size cache (Whale Mode)
│   ├── batch_rename.rs # Regex/numbering batch rename with 2-phase safe swap
│   ├── search.rs    # Multi-threaded fuzzy recursive search
│   ├── undo.rs      # Undo/Redo history stack & lossless 2-phase rename
│   ├── hash.rs      # Pure-Rust FIPS 180-4 SHA-256
│   ├── git_info.rs  # Zero-overhead .git/HEAD branch reader
│   └── view_worker.rs # Off-thread sorting & filtering worker
├── win/             # Thin Win32 FFI layer (zero third-party DLLs)
│   ├── wic.rs       # Direct COM Windows Imaging Component (HEIC, WebP, AVIF, GIF, RAW)
│   ├── shell_thumb.rs # Isolated STA IShellItemImageFactory video/3D/PDF extractor
│   ├── ole_drop.rs  # Native COM IDropTarget (Outlook attachments, Explorer, async virtual files)
│   ├── ole_drag.rs  # Native SHDoDragDrop + IShellItemArray drag-out to Explorer & Outlook
│   ├── hotkey_ipc.rs# System tray icon, global summon hotkey, USB hot-plug & single-instance IPC
│   ├── default_fm.rs# Per-user Windows default file manager registration & 1-click restore
│   ├── external_tools.rs # Auto-detection & safe CLI integration for 7-Zip and FFmpeg
│   ├── recycle.rs   # Direct O(1) NTFS $Recycle.Bin ($R/$I v2) implementation
│   ├── shell.rs     # ShellExecuteW, Open With, USB Eject, Properties, Run as Admin, Terminals
│   ├── clipboard.rs # Win32 CF_HDROP & Preferred DropEffect clipboard interop
│   ├── drives.rs    # 2-stage instant Win32 drive & isolated async free-space enumeration
│   └── fonts.rs     # Automatic Windows CJK/UI font fallback loader
└── ui/              # Custom GPU-rendered egui interface & overlays
```

### License

MIT License — see [LICENSE](LICENSE).

---

<a id="繁體中文"></a>

## 繁體中文

### 為什麼做 Velo？

Windows 內建檔案總管在大量檔案的資料夾容易卡頓、常被第三方右鍵外掛拖慢，也缺少高效率的鍵盤與雙窗格工作流。**Velo** 用 Rust + `egui` 從底層重新打造：

- **真正單檔免安裝（約 7.5 MB）**：單一 `velo.exe` 直接執行，零外部 DLL、免強制寫入系統登錄檔；設定以原子寫入保存於同層的 `velo.toml`。
- **Win32 原生極速引擎**：直接呼叫 `FindFirstFileExW`（`FIND_FIRST_EX_LARGE_FETCH`）批次非同步掃描、兩階段秒出磁碟機列舉（斷線 NAS/VPN 絕不拖慢本機硬碟）、`ReadDirectoryChangesW` 即時監控、Yazi 風格 LRU 目錄快取與 120 ms 預載、O(1) NTFS 資源回收筒與多執行緒極速永久刪除。
- **零 Shell 擴充卡頓、零版面抖動**：全向量 GPU 自繪圖示、獨立背景縮圖執行緒池，搭配固定保留高度的頂部纖細進度條，隨時保持極致流暢。

### 核心特色

#### 瀏覽、檢視模式與全格式縮圖
- **4 種虛擬化檢視模式（`Ctrl+1`–`4` / `Ctrl+滾輪`）**：詳細資料、精簡多欄清單、中縮圖、大縮圖，並支援**分資料夾記憶檢視模式**（例如漫畫／相簿資料夾自動維持大縮圖，開發資料夾維持詳細資料）。
- **雙執行緒池非同步縮圖引擎**：
  - **圖片**：純 Rust SIMD 解碼（`JPG`、`PNG`、`BMP`、`ICO`、`TIFF`、`TGA`，支援 **JPG EXIF 直拍自動轉正**）＋ Windows 原生 WIC 解碼（**iPhone `HEIC`/`HEIF`**、**`WebP`**、**`AVIF`**、**`GIF`** 與相機 **RAW**）。
  - **內建純 Rust 3D 模型棚燈渲染器**：免裝任何 3D 軟體，離線直接以 Z-Buffer + 三點棚燈渲染 `.stl`（二進位／ASCII，自動 Z-up 站正）、`.obj`、`.ply`、`.glb` 縮圖。
  - **獨立影片與系統縮圖執行緒池**：支援 `.mp4`、`.mkv`、`.mov`、`.avi`、`.wmv`、`.webm`、`.m4v`、`.flv`、`.m2ts` 等影片關鍵影格，以及 `.fbx`、`.3mf`、`.blend`、`.gltf`、`.pdf`。
- **`Space` 空白鍵瞬時快覽（Quick Look）**：
  - 圖片／漫畫大圖預覽（自動預載下一張，**`←`/`→` 零延遲翻頁**、滾輪縮放、拖曳平移）。
  - **3D 模型互動旋轉**：直接在預覽視窗用**滑鼠拖曳 360° 旋轉**與縮放。
  - 程式碼與純文字檔捲動檢視。
- **多分頁與自訂分頁名稱**：`Ctrl+T`/`W` 開關、`Alt+1`–`4` 秒切，**雙擊或右鍵分頁**可自訂名稱。
- **萬能網址列（`Ctrl+L`）**：麵包屑導覽、PowerShell 風格 **`Tab` 路徑自動補全**、支援 `>` 指令與 `/` 搜尋前綴。
- **秒切磁碟機（`Alt+D` / `Alt+F1`）**：開啟後直接按磁碟機代號（`C`、`D`、`Z`）單鍵跳轉（`Shift+字母` 開在新分頁）。

#### 效率與旗艦工具
- **雙向原生拖放（Outlook、檔案總管與各程式）**：支援從經典 Outlook 郵件附件（`CFSTR_FILEDESCRIPTORW` / `FILECONTENTS` / `IStream` / `IStorage`）、Windows 檔案總管直接拖入 Velo，也支援從 Velo 直接拖出至 Outlook 或 Windows 檔案總管（原生 `SHDoDragDrop` + `IShellItemArray`）。
- **右鍵拖放選單與空白處拉框多選**：按住**滑鼠右鍵拖曳**檔案至任意資料夾或窗格，放開即彈出「複製至此 / 移動至此 / 解壓縮至此 / 解壓縮至同名資料夾」；於詳細資料、清單與縮圖模式空白處按住左鍵即可**拉框選取多檔**並支援邊緣自動捲動。
- **7-Zip 自動偵測＋內建純 Rust ZIP**：內建純 Rust UTF-8 ZIP 壓縮／解壓（防範 ZIP-Slip、NTFS ADS、保留裝置名與壓縮炸彈），並自動偵測本機或同資料夾的 `7z.exe`，免打包即可支援 `.7z`、`.rar`、`.tar`、`.gz`、`.xz`、`.iso`、`.cab`、`.zst`。
- **內建圖片轉檔縮放與 FFmpeg 影片轉檔**：
  - **圖片（免裝外部程式）**：純 Rust + Windows WIC 引擎，支援從 `HEIC`/`WebP`/`RAW` 與常見圖片批次轉為 `JPG`、`PNG`、`BMP`、`ICO`、`TIFF`（偵測到 `ffmpeg.exe` 時再解鎖 `WebP`/`AVIF`），提供比例縮放、90°/180°/270° 旋轉、水平／垂直翻轉、黑白灰階、透明底色填滿、`converted\` 子資料夾輸出與轉檔後回收原檔。
  - **影片（自動偵測 `ffmpeg.exe`）**：一鍵轉為 `MP4 (H.264)`、`MP4 (H.265/HEVC)`、`MKV`、`WebM (VP9)`、`MOV`、`GIF`，或抽取 `MP3` / `M4A` / `WAV` 音軌，支援畫質預設、解析度與 FPS 上限、靜音、`-c copy` 免重編極速轉封裝與時間片段裁切。
- **系統匣常駐、全域喚出快捷鍵與預設檔案管理員模式**：點擊 `X` 隱藏至右下角系統匣常駐（右鍵選單「結束 Velo」完整關閉，可於設定切換），支援自訂全域快捷鍵（如 `Alt+Shift+E`、`Ctrl+Alt+E`）從任意視窗秒喚 Velo 至前景（含單一實例 IPC），並提供免管理員權限、僅影響目前使用者的「設為 Windows 預設檔案管理員」一鍵開關與隨時還原總管按鈕。
- **雙窗格（`F3`）與左右資料夾比對（`Ctrl+D`）**：即時標記獨有／較新／較舊／大小不同，一鍵左右同步。
- **Whale 空間分析模式（`Ctrl+Shift+W`）**：平行計算資料夾容量，依大小排序並顯示佔比熱力條，切換下層資料夾時持續維持啟用直到再次關閉。
- **三階段重複檔案掃描器（`Ctrl+Shift+F`）**：檔案大小 → 頭尾 4KB 雜湊 → 完整 SHA-256，自動勾選重複副本（保留最舊原檔）並一鍵送進資源回收筒。
- **檔案暫存架 File Shelf（`Alt+S`）**：像跨資料夾購物車，沿路收集各地檔案後一次複製、移動或回收。
- **屬性檢視器（`Alt+I`）**：右側面板顯示詳細中繼資料、彩色標籤、背景非同步文字快覽與按需 SHA-256 雜湊計算。
- **批次重新命名**：支援正規表達式、尋找取代與流水號，含快取即時預覽、衝突偵測與兩階段無損安全交換。
- **完整 Windows 操作**：**BitLocker 加密 USB 偵測與一鍵原生解鎖**（`WM_DEVICECHANGE` 自動偵測插拔、免管理員權限、解鎖後自動開啟）、右鍵「開啟檔案方式…」、側邊欄 USB **安全退出裝置（Eject）**與磁碟內容、`Alt+Enter` 原生內容視窗、以系統管理員身分執行、目前資料夾秒開 PowerShell（`Ctrl+\``）與 CMD（`Ctrl+Shift+\``）、復原／重做（`Ctrl+Z`/`Y`）與 Git 分支顯示。

#### 外觀、多語系與內建快捷鍵圖解
- **6 套精選主題**：Velo Dark、Catppuccin Mocha、Tokyo Night、Nord、One Dark、Clean Light（同步 Windows 原生深／淺色標題列）。
- **4 國語言即時切換（`Ctrl+,`）**：繁體中文、English、简体中文、日本語。
- **內建視覺化快捷鍵速查圖表（`Shift + /` 或 `?`）**：原生 GPU 繪製的 2×2 圖解面板，自動隨語言與主題切換（支援中文輸入法全形 `？`）。

### 常用快捷鍵速查

| 分類 | 快捷鍵 | 功能說明 |
| :--- | :--- | :--- |
| **導覽與分頁** | `Alt + ← / → / ↑` | 上一頁 / 下一頁 / 返回上層資料夾 |
| | `Alt + D` / `Alt + F1` | 快速切換磁碟機（再按 `C` / `D` / `Z` 秒切） |
| | `Ctrl + L` | 萬能網址列（`Tab` 自動補全、`>` 指令、`/` 搜尋） |
| | `Ctrl + T` / `Ctrl + W` | 新分頁 / 關閉分頁 |
| | `Alt + 1`–`4` | 直接切換至第 1–4 個分頁 |
| **檢視與快覽** | `Ctrl + 1`–`4` | 詳細資料 / 精簡清單 / 中縮圖 / 大縮圖 |
| | `Ctrl + 滾輪` | 平滑切換 4 種檢視模式 |
| | `Space` | 瞬時快覽（圖片 `←`/`→` 翻頁、3D 拖曳旋轉、文字） |
| **檔案操作** | `Ctrl + C / X / V` | 複製 / 剪下 / 貼上（背景佇列） |
| | `F2` | 原地重新命名 |
| | `Del` / `Shift + Del` | 極速移至資源回收筒 / 多執行緒永久刪除 |
| | `Ctrl + Z` / `Ctrl + Y` | 復原 / 重做 |
| | `Ctrl + Shift + N` / `Ctrl + Alt + N` | 新增資料夾 / 新增檔案 |
| | `Alt + Enter` | 開啟 Windows 原生「內容」視窗 |
| | `Ctrl + \`` / `Ctrl + Shift + \`` | 在目前資料夾開啟 PowerShell / CMD（亦支援 `Alt+T`） |
| **搜尋與模式** | 直接打字 `A–Z` | 即時模糊篩選目前資料夾（`Esc` 清除） |
| | `Ctrl + F` | 多執行緒遞迴搜尋 |
| | `Ctrl + Shift + F` | 三階段重複檔案掃描清理 |
| | `Ctrl + K` | 指令面板與常用資料夾跳轉 |
| | `F3` / `Tab` | 切換雙窗格 / 切換左右焦點 |
| | `Ctrl + D` | 雙窗格差異比對 |
| | `Alt + S` | 檔案暫存架（加入選取項 / 開關托盤） |
| | `Alt + I` | 開關右側屬性檢視器 |
| | `Ctrl + Shift + W` | Whale 空間分析模式 |
| | `Ctrl + H` | 顯示／隱藏隱藏與系統檔案 |
| | `Ctrl + ,` | 設定（語言、主題、預設行為） |
| | `Shift + /`（`?` / `？`） | 顯示內建視覺化快捷鍵速查圖表 |

### 檔案操作注意事項

- F2 改名時若有同名檔案，程式會停止改名。內置 ZIP 解壓會保留兩份同名檔案。若後續項目失敗，已解壓的檔案會保留。
- 內置 ZIP 使用串流讀寫。單項上限為 1 GiB，最多 65,534 項。壓縮檔及解壓後的總容量均須小於 4 GiB。較大檔案或 ZIP64 請使用 7-Zip。
- 雙窗比對只檢查目前這一層。同名子目錄會標示為未比對。兩邊完成掃描後才可同步。
- 同一磁碟內搬移、自動改名和合併資料夾可復原。覆寫檔案或以複製後刪除的方式搬移，會清除之前的復原記錄。操作前請備份重要資料。
- 清理重複檔案時，每組至少保留一份。回收前會再核對 SHA-256。
- 匯出 WebP 需要支援 libwebp 的 FFmpeg。匯出 AVIF 還需要 AVIF 封裝器和支援靜態圖片的 libaom-av1。

### 下載、驗證與從原始碼編譯

可直接到 [GitHub Releases](https://github.com/dddream/velo/releases) 下載單檔免安裝的 `velo.exe`（附 `SHA256SUMS.txt` 與 GitHub 建置來源證明，詳見 [SECURITY.md](SECURITY.md)）：

```powershell
gh attestation verify velo.exe --owner dddream
Get-FileHash velo.exe -Algorithm SHA256
```

在 Windows 安裝 Rust 1.88 或以上版本及 Visual C++ 建置工具後，可自行編譯。

```powershell
git clone https://github.com/dddream/velo.git
cd velo
cargo test --locked
cargo build --release --locked
```

編譯完成後的單一執行檔位於 `target\release\velo.exe`。

### 授權條款

採用 MIT 授權條款，詳見 [LICENSE](LICENSE)。
