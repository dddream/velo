# Velo — Ultra-Fast Single-File Portable Windows File Manager

<p align="center">
  <strong>A blazing-fast, zero-bloat Windows file manager built in Rust &amp; egui — ships as a single ~7.4 MB portable <code>.exe</code> with zero external DLLs.</strong>
</p>

<p align="center">
  <a href="#english"><strong>English</strong></a> ·
  <a href="#繁體中文"><strong>繁體中文</strong></a>
</p>

---

<a id="english"></a>

## English

### Why Velo?

Windows File Explorer is notoriously sluggish on large directories, prone to third-party Shell extension freezes, and lacks modern keyboard-driven power workflows. **Velo** solves this from first principles:

- **Single Portable Executable (~7.4 MB)** — Zero installers, zero third-party DLLs, zero registry bloat. Settings persist to a portable `config.toml` right next to `velo.exe`.
- **Native Win32 I/O Speed** — Batched async directory scanning via `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`), overlapped `ReadDirectoryChangesW` live file watching, off-thread sorting/filtering, Yazi-style LRU `DirCache` with 120 ms lookahead preloading, and O(1) NTFS `$Recycle.Bin` + multi-threaded Fast Delete.
- **Zero Explorer Shell Extension Freezes** — Custom GPU-rendered vector icons and strictly isolated background thumbnail workers keep the UI responsive at all times.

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
- **Dual-Pane (`F3`) & Live Folder Diff (`Ctrl+D`)**: Side-by-side folder comparison (Only Here / Newer / Older / Size Diff) with 1-click L→R and R→L sync.
- **Whale Space Analyzer (`Ctrl+Shift+W`)**: Parallel folder size calculation sorted largest-first with proportional heat bars.
- **3-Stage Duplicate File Finder (`Ctrl+Shift+F`)**: Size grouping → parallel 4 KB head+tail hash → full SHA-256, with auto-selection of redundant copies and safe Recycle Bin cleanup.
- **File Shelf (`Alt+S`)**: Cross-folder staging tray ("shopping cart") to collect files across multiple folders and copy, move, or recycle them in one batch.
- **File Inspector (`Alt+I`)**: Collapsible right panel with metadata, Color Tags, text preview, and on-demand pure-Rust SHA-256 checksum.
- **Batch Rename**: Regex / find-replace / numbering with live collision preview and safe 2-phase cycle-swap execution.
- **Built-In Pure-Rust ZIP (`Compress to ZIP` / `Extract Here`)**: UTF-8 filenames, SIMD Deflate, and strict ZIP-Slip traversal protection.
- **Windows Essentials**: Drag & Drop (folders, dual-pane, sidebar, shelf, and external OS drop), `Alt+Enter` native Properties, Run as Administrator, PowerShell (`Ctrl+\``) & CMD (`Ctrl+Shift+\``) launchers, Undo/Redo stack (`Ctrl+Z` / `Ctrl+Y`), and `.git/HEAD` branch badge.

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

### Download & Verification

Grab the standalone portable `velo.exe` from the [GitHub Releases](https://github.com/dddream/velo/releases) page — double-click and run, no installation required.

Official CI releases include `SHA256SUMS.txt` and a cryptographic GitHub Build Provenance Attestation (see [SECURITY.md](SECURITY.md)):

```powershell
gh attestation verify velo.exe --owner dddream
Get-FileHash velo.exe -Algorithm SHA256
```

### Build from Source

Requires Rust (1.80+) on Windows (`x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnu` with LLD):

```powershell
git clone https://github.com/dddream/velo.git
cd velo
cargo test
cargo build --release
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
│   ├── archive.rs   # Pure-Rust UTF-8 ZIP compressor & ZIP-Slip-safe extractor
│   ├── dedup.rs     # 3-stage parallel duplicate file finder (Size -> 4KB -> SHA-256)
│   ├── diff.rs      # Dual-pane folder diff & sync classifier
│   ├── dir_cache.rs # Yazi-inspired LRU directory cache & lookahead preload
│   ├── dir_size.rs  # Parallel recursive folder size cache (Whale Mode)
│   ├── batch_rename.rs # Regex/numbering batch rename with 2-phase safe swap
│   ├── search.rs    # Multi-threaded fuzzy recursive search
│   ├── undo.rs      # Undo/Redo history stack
│   ├── hash.rs      # Pure-Rust FIPS 180-4 SHA-256
│   ├── git_info.rs  # Zero-overhead .git/HEAD branch reader
│   └── view_worker.rs # Off-thread sorting & filtering worker
├── win/             # Thin Win32 FFI layer (zero third-party DLLs)
│   ├── wic.rs       # Direct COM Windows Imaging Component (HEIC, WebP, AVIF, GIF, RAW)
│   ├── shell_thumb.rs # Isolated STA IShellItemImageFactory video/3D/PDF extractor
│   ├── recycle.rs   # Direct O(1) NTFS $Recycle.Bin ($R/$I v2) implementation
│   ├── shell.rs     # ShellExecuteW, Properties, Run as Admin, PowerShell/CMD launchers
│   ├── clipboard.rs # Win32 CF_HDROP & Preferred DropEffect clipboard interop
│   ├── drives.rs    # Native Win32 drive & free-space enumeration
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

- **真正單檔免安裝（約 7.4 MB）**：單一 `velo.exe` 直接執行，零外部 DLL、不寫入系統登錄檔；設定以可攜式 `config.toml` 儲存在執行檔同層。
- **Win32 原生極速引擎**：直接呼叫 `FindFirstFileExW`（`FIND_FIRST_EX_LARGE_FETCH`）批次非同步掃描、`ReadDirectoryChangesW` 即時監控、Yazi 風格 LRU 目錄快取與 120 ms 預載、O(1) NTFS 資源回收筒與多執行緒極速永久刪除。
- **零 Shell 擴充卡頓**：全向量 GPU 自繪圖示，影片與系統縮圖隔離於獨立背景執行緒，介面隨時保持流暢。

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
- **雙窗格（`F3`）與左右資料夾比對（`Ctrl+D`）**：即時標記獨有／較新／較舊／大小不同，一鍵左右同步。
- **Whale 空間分析模式（`Ctrl+Shift+W`）**：平行計算資料夾容量，依大小排序並顯示佔比熱力條。
- **三階段重複檔案掃描器（`Ctrl+Shift+F`）**：檔案大小 → 頭尾 4KB 雜湊 → 完整 SHA-256，自動勾選重複副本（保留最舊原檔）並一鍵送進資源回收筒。
- **檔案暫存架 File Shelf（`Alt+S`）**：像跨資料夾購物車，沿路收集各地檔案後一次複製、移動或回收。
- **屬性檢視器（`Alt+I`）**：右側面板顯示詳細中繼資料、彩色標籤、文字快覽與按需 SHA-256 雜湊計算。
- **批次重新命名**：支援正規表達式、尋找取代與流水號，含衝突偵測與兩階段安全交換。
- **內建純 Rust ZIP 壓縮／解壓**：右鍵一鍵壓縮或解壓，完整支援 UTF-8 中文檔名並防範 ZIP-Slip 路徑穿越。
- **完整 Windows 操作**：滑鼠拖曳（資料夾／雙窗格／側邊欄／暫存架／跨程式拖入）、`Alt+Enter` 原生內容視窗、以系統管理員身分執行、目前資料夾秒開 PowerShell（`Ctrl+\``）與 CMD（`Ctrl+Shift+\``）、復原／重做（`Ctrl+Z`/`Y`）與 Git 分支顯示。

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

### 下載、驗證與從原始碼編譯

可直接到 [GitHub Releases](https://github.com/dddream/velo/releases) 下載單檔免安裝的 `velo.exe`（附 `SHA256SUMS.txt` 與 GitHub 建置來源證明，詳見 [SECURITY.md](SECURITY.md)）：

```powershell
gh attestation verify velo.exe --owner dddream
Get-FileHash velo.exe -Algorithm SHA256
```

或於 Windows 安裝 Rust 後自行編譯：

```powershell
git clone https://github.com/dddream/velo.git
cd velo
cargo test
cargo build --release
```

編譯完成後的單一執行檔位於 `target\release\velo.exe`。

### 授權條款

採用 MIT 授權條款，詳見 [LICENSE](LICENSE)。
