# Velo — Ultra-Fast Single-File Portable Windows File Manager

<p align="center">
  <strong>A portable Windows file manager built with Rust and egui. Run Velo from a single <code>.exe</code>. Some optional tools require separate software.</strong>
</p>

<p align="center">
  <a href="#english"><strong>English</strong></a> ·
  <a href="#繁體中文"><strong>繁體中文</strong></a> ·
  <a href="CHANGELOG.md"><strong>Changelog / 版本紀錄</strong></a>
</p>

---

<a id="english"></a>

## English

[Keyboard shortcuts in Velo 0.7.0](#keyboard-shortcuts) · [Changes for 2026-12-17](CHANGELOG.md#english)

### Why Velo?

Windows File Explorer is notoriously sluggish on large directories, prone to third-party Shell extension freezes, and lacks modern keyboard-driven power workflows. **Velo** solves this from first principles:

- **Portable executable** — Run `velo.exe` directly. Velo stores settings in `velo.toml` next to the executable. If you enable the thumbnail disk cache, it uses the current Windows user's local profile.
- **Native Win32 I/O Speed** — Batched async directory scanning via `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`), 2-stage instant drive enumeration (offline NAS/VPN never blocks local drives), overlapped `ReadDirectoryChangesW` live file watching, off-thread sorting/filtering, Yazi-style LRU `DirCache` with 120 ms lookahead preloading, and O(1) NTFS `$Recycle.Bin` + multi-threaded Fast Delete.
- **Zero Explorer Shell Extension Freezes** — Custom GPU-rendered vector icons, strictly isolated background thumbnail workers, and a fixed-height top progress strip (zero layout shift) keep the UI responsive at all times.

### Key Features

#### Work across folders

1. Open a source folder and a destination folder with `F3`. Press `Alt+W` to name and save the workspace. Velo stores the tabs, titles, pins, sort order and active tab for each pane in `velo.toml`. Open the same dialog to switch back to the previous layout during this session. Restoring a workspace leaves file transfers running.
2. Right-click a tab to pin it. Unpin it before closing. Use `Alt+A` to find an open tab by name or path, or `Ctrl+P` to find a favorite or frequently visited folder. `Ctrl+Shift+T` reopens the most recently closed tab in its original pane. The last 20 closed tabs stay in memory until exit.
3. Select a ZIP file and press `Space` to browse its folders without extracting files. Use `Ctrl+F` to filter that folder, `Enter` to open a subfolder or preview a small text file, `Alt+Up` to go back and `Esc` to close. Double-clicking a ZIP in the main file list still opens the default app.
4. For repeated searches, press `Ctrl+F`, choose **Memory index**, then **Build & search**. Change the query, extension or minimum size to filter the same snapshot. Select **Refresh index** after files change. Only watched folders can trigger a change warning. Switch to **Live search** or clear the index to release it.

**Limits**

Velo keeps one index in memory, with at most 250,000 entries and 24 MiB of name and parent-path text. The search panel reports partial coverage and displays up to 5,000 matches. Live search remains the default. The ZIP browser is read-only and supports standard single-volume ZIP files with UTF-8 names. Text previews require unencrypted stored or Deflate entries up to 64 KiB after decompression. ZIP64 and split archives require a separate archive tool.

#### Photos, disk space and archives

- Press `Ctrl+5` for rows of photos that preserve each image's aspect ratio. In settings (`Ctrl+,`), enable disk caching to reuse thumbnails after restarting Velo. The cache is **off by default**. It stores unencrypted thumbnails of eligible local files in `%LOCALAPPDATA%\Velo\Thumbnails\v1` with limits of 256 MiB and 8,192 entries. Network drives are excluded. Use the clear button to remove cached thumbnails.
- Press `Alt+M` to scan the current folder or right-click a folder and choose the treemap. Click a tile to explore its contents. Areas represent logical file sizes. The scan skips reparse points and reports unreadable items. The sum can differ from allocated space.
- Select a 7z, RAR or ISO file and press `Space` to browse it in read-only mode with an installed copy of 7-Zip. The browser supports small unencrypted UTF-8 text previews up to 64 KiB. ZIP and CBZ use Velo's built-in reader.

#### Network drives and remote transfers

Press `Alt+N` to open **Network & servers**.

- **Windows shares** — Open an existing mapped drive or enter a path such as `\\NAS\Photos`. Leave the credentials blank for your Windows account. Open it directly or choose a free drive letter for a temporary mapping until sign-out. You can also paste an accessible path into the address bar (`Ctrl+L`).
- **SFTP** — Install Git for Windows with SFTP-capable curl. Enter the host, port, account and remote folder (start with `/`). Verify the server's SHA-256 host key fingerprint with the administrator before entering it, or use a trusted entry in `known_hosts`.
- **FTP and explicit FTPS** — These use Windows curl. Prefer SFTP or FTPS. Plain FTP sends the password and files without encryption and requires explicit consent.
- Select one file to upload or download. You can also create a remote directory, rename items or delete them after confirmation. **Server deletions cannot be undone in Velo.** Velo does not save passwords to its settings. An interrupted upload can leave a temporary file on the server. Check the destination before retrying.

#### Browsing, Views & Thumbnails
- **5 virtualized view modes (`Ctrl+1`–`Ctrl+5` and `Ctrl+Wheel`)** — Details, Compact List, Medium Thumbnails, Large Thumbnails and Photos. Velo remembers the view for each folder.
- **Dual-Pool Async Thumbnail Engine**:
  - **Images**: Pure-Rust SIMD decoding (`JPG`, `PNG`, `BMP`, `ICO`, `TIFF`, `TGA`) with **JPEG EXIF auto-orientation** + native Windows WIC decoding for **iPhone `HEIC`/`HEIF`**, **`WebP`**, **`AVIF`**, **`GIF`**, and camera **RAW** (`DNG`, `CR2`, `CR3`, `NEF`, `ARW`, etc.).
  - **Built-In Pure-Rust 3D Model Studio Renderer**: Z-buffer shaded 3D thumbnails for `.stl` (binary & ASCII, auto Z-up correction), `.obj`, `.ply`, and `.glb` — works offline with zero external 3D apps installed.
  - **Isolated Video & OS Media Thumbnails**: Dedicated STA background workers extract keyframes for `.mp4`, `.mkv`, `.mov`, `.avi`, `.wmv`, `.webm`, `.m4v`, `.flv`, `.m2ts`, plus `.fbx`, `.3mf`, `.blend`, `.gltf`, and `.pdf` without ever blocking photo or UI threads.
- **Spacebar Quick Look (`Space`)**: Instant lightbox preview for images/comics (`←`/`→` zero-latency flipping with next-image preload, wheel zoom & drag pan), **interactive 360° mouse-drag 3D model orbit**, and scrollable text/code preview.
- **Tabs & Custom Tab Names**: Multi-tab browsing (`Ctrl+T` / `Ctrl+W`, `Alt+1`–`4` jump), plus double-click or right-click any tab to set a custom title.
- **Omnibar with `Tab` Autocomplete (`Ctrl+L`)**: Breadcrumb bar + PowerShell-style `Tab` / `Shift+Tab` folder completion + `> Command` and `/ Search` prefixes.
- **Quick Drive Switcher** — Press `Alt+D`, then a drive letter such as `C`, `D` or `Z`. Hold `Shift` with the letter to open the drive in a new tab.

#### Power Tools & Productivity
- **Bidirectional Drag & Drop (Outlook, Explorer & More)**: Drag files/emails/attachments **into** Velo from Classic Outlook (`CFSTR_FILEDESCRIPTORW` / `FILECONTENTS` / `IStream` / `IStorage`), Windows Explorer, and browsers — and drag files **out of** Velo directly into Outlook, Windows Explorer (`SHDoDragDrop` + `IShellItemArray`), and other apps.
- **Right-Drag Action Menu & Rubber-Band Marquee Multi-Select**: Drag with the **right mouse button** onto any folder or pane for an Explorer-style menu (`Copy Here`, `Move Here`, `Extract Here`, `Extract to Folder`); click-drag on empty space (with edge auto-scroll) to marquee-select multiple items in Details, List, and Thumbnail views.
- **7-Zip Auto-Detection + Built-In Pure-Rust ZIP**: Built-in UTF-8 ZIP compressor/extractor (with strict ZIP-Slip, ADS, reserved-name, and decompression-bomb guards), plus automatic detection of system/portable `7z.exe` for `.7z`, `.rar`, `.tar`, `.gz`, `.xz`, `.iso`, `.cab`, and `.zst` archives.
- **Built-In Image Converter/Resizer & FFmpeg Video Converter**:
  - **Images (Zero External Tools Required)**: Convert & batch-resize to `JPG`, `PNG`, `BMP`, `ICO`, `TIFF` (plus `WebP`/`AVIF` when `ffmpeg.exe` is present) from `HEIC`/`WebP`/`RAW`/standard photos — with aspect-ratio resize presets, 90°/180°/270° rotation, H/V flip, grayscale, transparent alpha-fill background, `converted\` subfolder output, and optional recycle-originals.
  - **Video (Auto-Detected `ffmpeg.exe`)**: Convert to `MP4 (H.264)`, `MP4 (H.265/HEVC)`, `MKV`, `WebM (VP9)`, `MOV`, `GIF`, or extract `MP3` / `M4A` / `WAV` audio — with quality tiers, max resolution, FPS cap, mute, lossless fast remux (`-c copy`), and time trimming.
- **System Tray, Global Summon Hotkey & Default File Manager Mode**: Click `X` to tuck Velo into the Windows System Tray (right-click tray icon → **Quit Velo** to fully exit; toggleable in Settings), configure a system-wide hotkey (`Alt+Shift+E`, `Ctrl+Alt+E`, etc.) to summon Velo from any app with single-instance IPC, plus an optional per-user (no Admin required) 1-click toggle in Settings (`Ctrl+,`) to set Velo as Windows' default folder handler — with 1-click restore to Explorer anytime.
- **Dual-Pane (`F3`) & Live Folder Diff (`Ctrl+D`)**: Side-by-side folder comparison (Only Here / Newer / Older / Size Diff) with 1-click L→R and R→L sync.
- **Folder sizes** — Press `Alt+M` and choose the size list to see up to 2,048 of the largest items in the current scan. To sort the main file pane by size as you browse, use `Ctrl+K` and search for Whale.
- **Duplicate files** — Press `Ctrl+F` and select the duplicate finder. Velo compares file sizes, samples each file and verifies matches with SHA-256.
- **File Shelf** — Right-click selected items and choose **Add to Shelf**. Collect files from several folders, then copy, move or recycle them together.
- **File Inspector (`Alt+I`)**: Collapsible right panel with metadata, Color Tags, async text preview, and on-demand pure-Rust SHA-256 checksum.
- **Batch Rename**: Regex / find-replace / numbering with cached live collision preview and lossless 2-phase cycle-swap execution.
- **Windows Essentials** — **BitLocker USB detection & 1-click native unlock** (auto-detects USB plug/unplug via `WM_DEVICECHANGE` and auto-opens once unlocked, zero Admin needed), `Open With…` picker, USB **Safely Eject** & Drive Properties in sidebar, `Alt+Enter` native Properties, Run as Administrator, PowerShell and CMD in the current folder, Undo/Redo stack (`Ctrl+Z` / `Ctrl+Y`), and `.git/HEAD` branch badge.

#### Appearance & Localization
- **6 Curated Themes**: Velo Dark, Catppuccin Mocha, Tokyo Night, Nord, One Dark, and Clean Light (synced with native Windows dark/light title bar).
- **4 Live Languages (`Ctrl+,`)**: English, 繁體中文, 简体中文, and 日本語.
- **Keyboard help** — Press `F1` or `?` to see the shortcuts for your current layout.

### Keyboard Shortcuts

New installations use **Simple**. If you keep your `velo.toml` when upgrading from 0.6, Velo selects **Classic**. To switch, press `Ctrl+,` and choose a layout under **System Integration**.

- Hold `Alt` for **0.5 seconds** to see the key hints. Keep holding `Alt` and press a shown key, such as `W` for workspaces. Release `Alt` to hide them.
- Press `F1` or `?` for the shortcut guide. Press `Ctrl+K` to find a command by name, such as **Add to Shelf** or **PowerShell**.

#### Simple and Classic

Classic keeps all 0.6 shortcuts and adds the new ones. In Classic, `Alt+T` opens PowerShell directly and `Alt+S` uses the current selection.

| Task | Simple | Classic |
| --- | --- | --- |
| Find an open tab | `Alt+A` | `Alt+A` or `Ctrl+Shift+A` |
| Save or restore a workspace | `Alt+W` | `Alt+W` or `Ctrl+Shift+S` |
| Open network drives and servers | `Alt+N` | `Alt+N` or `Ctrl+Shift+R` |
| Switch between panes | `Tab` | `Tab` or `F6` |
| Switch drives | `Alt+D` | `Alt+D` or `Alt+F1` |
| Create a file | `Ctrl+N` | `Ctrl+N` or `Ctrl+Alt+N` |
| Search for duplicate files | `Ctrl+F` → duplicate files | Same, or `Ctrl+Shift+F` |
| Open the disk usage treemap | `Alt+M` | `Alt+M` or `Ctrl+Shift+M` |
| View a list sorted by size | `Alt+M` → size list | Same |
| Toggle size analysis in the main pane | `Ctrl+K` → Whale | Also `Ctrl+Shift+W` |
| Open PowerShell | `Alt+T` → PowerShell | `Alt+T` or `` Ctrl+` `` |
| Open Command Prompt | `Alt+T` → CMD | `Alt+Shift+T` or `` Ctrl+Shift+` `` |
| Show or hide the shelf | `Alt+S` | `Alt+S` with no selection |
| Add selected files to the shelf | Right-click → **Add to Shelf** | Same, or `Alt+S` with a selection |
| Open the command palette | `Ctrl+K` | `Ctrl+K` or `Ctrl+Shift+P` |
| Redo | `Ctrl+Y` | `Ctrl+Y` or `Ctrl+Shift+Z` |

#### Shared shortcuts

| Shortcut | Action |
| --- | --- |
| `Alt+←` / `Alt+→` / `Alt+↑` | Go back, forward or up one folder |
| `Enter` / `Backspace` | Open the selected item / go up one folder when the filter is empty |
| `Ctrl+L` | Edit the path. Use `Tab` to complete a folder name. |
| `Ctrl+P` | Find a favorite or frequently visited folder |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | Open, close or reopen a tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Go to the next or previous tab |
| `Alt+1` to `Alt+4` | Go to one of the first four tabs |
| `F3` | Toggle dual panes |
| `Ctrl+D` | Compare both folders |
| `Ctrl+1` to `Ctrl+5` or `Ctrl+Wheel` | Switch between Details, Compact List, Medium Thumbnails, Large Thumbnails and Photos |
| `Ctrl+H` / `Alt+I` | Toggle hidden files / the inspector |
| `F5` | Refresh the current folder and drives |
| `Space` | Preview a file or browse a supported archive |
| Type in the file list / `Esc` | Filter this folder / clear the filter |
| `Ctrl+F` | Search this folder and its subfolders. Inside a ZIP, filter the current folder. |
| `Ctrl+A` | Select all visible items |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy, cut or paste files |
| `Ctrl+Shift+N` / `F2` | Create a folder / rename the selection |
| `Delete` / `Shift+Delete` | Move to the Recycle Bin / request confirmation for permanent deletion |
| `Ctrl+Z` | Undo |
| `Alt+Enter` | Show Windows properties |

### Opening another window

Run `velo.exe --new-window` to open a separate window. All windows in the same portable folder share `velo.toml`. A hidden, empty `velo.toml.lock` coordinates saves. Leave this file in place. It can remain after exit.

Each window saves its own changes. If two windows change the same setting, named item or pane's tabs, the last successful edit wins. Save a named workspace before changing a layout you want to keep. Velo displays a warning and retries if a save fails. Use a writable folder for the executable. Saving rewrites TOML formatting and comments.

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

[Velo 0.7.0 快捷鍵](#常用快捷鍵速查) · [2026-12-17 版本紀錄](CHANGELOG.md#繁體中文)

### 為什麼做 Velo？

Windows 內建檔案總管在大量檔案的資料夾容易卡頓、常被第三方右鍵外掛拖慢，也缺少高效率的鍵盤與雙窗格工作流。**Velo** 用 Rust + `egui` 從底層重新打造：

- **單檔免安裝**。直接執行 `velo.exe`。Velo 會把設定儲存至同一個資料夾內的 `velo.toml`。如啟用縮圖磁碟快取，Velo 會將縮圖儲存至目前 Windows 使用者的本機資料夾。
- **Win32 原生極速引擎**：直接呼叫 `FindFirstFileExW`（`FIND_FIRST_EX_LARGE_FETCH`）批次非同步掃描、兩階段秒出磁碟機列舉（斷線 NAS/VPN 絕不拖慢本機硬碟）、`ReadDirectoryChangesW` 即時監控、Yazi 風格 LRU 目錄快取與 120 ms 預載、O(1) NTFS 資源回收筒與多執行緒極速永久刪除。
- **零 Shell 擴充卡頓、零版面抖動**：全向量 GPU 自繪圖示、獨立背景縮圖執行緒池，搭配固定保留高度的頂部纖細進度條，隨時保持極致流暢。

### 核心特色

#### 跨資料夾工作

1. 按 `F3` 開啟雙窗。在左右兩窗分別開啟來源及目的資料夾。按 `Alt+W`，輸入工作區名稱並儲存。Velo 會在 `velo.toml` 記錄左右窗的分頁、名稱、固定狀態、排序及使用中的分頁。你可以在同一個對話框返回上一個工作區。切換時，檔案傳輸會繼續執行。
2. 在分頁上按右鍵，選取「固定分頁」。關閉前先取消固定。按 `Alt+A` 可用名稱或路徑搜尋已開啟的分頁。按 `Ctrl+P` 可搜尋常用資料夾和最愛。按 `Ctrl+Shift+T` 可在原來的窗格重開分頁。Velo 會記住最近關閉的 20 個分頁，直至程式結束。
3. 選取 ZIP 檔案，按空白鍵即可瀏覽內容。按 `Ctrl+F` 篩選目前資料夾。按 `Enter` 進入子資料夾或預覽小型文字檔。按 `Alt+↑` 返回上一層。按 `Esc` 關閉。雙擊主清單中的 ZIP 檔案仍會開啟預設應用程式。
4. 如需多次搜尋同一個目錄，按 `Ctrl+F`，選取「記憶體索引」，再按「建立並搜尋」。更改關鍵字、副檔名或檔案大小下限後，Velo 會直接篩選索引。檔案有變更後，請按「更新索引」。只有受監察的資料夾會觸發變更提示。切換至「即時搜尋」或按「清除」可釋放索引。

**使用限制**

Velo 預設使用即時搜尋。記憶體只保留一份索引，最多收錄 250,000 個項目。檔名及上層路徑文字的總上限為 24 MiB。收錄不完整時，介面會顯示提示。每次最多顯示 5,000 個搜尋結果。ZIP 瀏覽器只供讀取，支援使用 UTF-8 檔名的普通單卷 ZIP。文字預覽支援未加密的儲存或 Deflate 格式，解壓後上限為 64 KiB。請使用其他壓縮工具處理 ZIP64 或分卷檔案。

#### 相片、磁碟空間及壓縮檔

- 按 `Ctrl+5`，以原比例排列相片。按 `Ctrl+,` 開啟設定，勾選「儲存本機縮圖至磁碟（未加密）」。下次啟動 Velo 時，可重用已儲存的縮圖。此功能**預設關閉**。快取位置為 `%LOCALAPPDATA%\Velo\Thumbnails\v1`。上限為 256 MiB 或 8,192 個項目。Velo 只快取符合條件的本機檔案，略過網絡磁碟。可在設定中清除快取。
- 按 `Alt+M` 掃描目前資料夾。也可以在資料夾上按右鍵，選取「磁碟空間樹狀圖」。按一下方塊可查看內容。方塊面積按檔案的邏輯大小計算。掃描會略過重新分析點，並顯示無法讀取的項目數量。總數可能與實際佔用的磁碟空間不同。
- 安裝 7-Zip 後，選取 7z、RAR 或 ISO 檔案，再按空白鍵。可唯讀瀏覽資料夾，以及預覽不超過 64 KiB 的未加密 UTF-8 文字檔。ZIP 和 CBZ 使用內置讀取器。

#### 網絡磁碟及遠端檔案傳輸

按 `Alt+N` 開啟「網絡磁碟及伺服器」。

- **Windows 共用資料夾**。選取已連接的磁碟機，或輸入路徑，例如 `\\NAS\Photos`。如要使用目前的 Windows 帳戶，請留空帳戶和密碼。選取「直接開啟」，或選取可用的磁碟機代號。臨時對應會在登出 Windows 時解除。如已有存取權，也可以按 `Ctrl+L`，直接貼上路徑。
- **SFTP**。安裝包含 SFTP 版 curl 的 Git for Windows。輸入主機、連接埠、帳戶和遠端路徑。可先使用 `/`。請向管理員核對伺服器的 SHA-256 主機金鑰指紋，再輸入指紋。也可使用 `known_hosts` 內已核對的記錄。
- **FTP 和顯式 FTPS**。兩者均使用 Windows 的 curl。建議使用 SFTP 或 FTPS。一般 FTP 會以明文傳送密碼和檔案。你必須先確認接受此風險。
- 每次可選取一個檔案上傳或下載。也可以建立遠端資料夾、重新命名或確認刪除。**Velo 無法復原已在伺服器刪除的項目。** Velo 不會把密碼寫入設定檔。上傳中斷後，伺服器可能留有暫存檔。重試前請先檢查目的資料夾。

#### 瀏覽、檢視模式與全格式縮圖
- **5 種虛擬化檢視模式**。按 `Ctrl+1` 至 `Ctrl+5` 或使用 `Ctrl+滾輪`，切換詳細資料、精簡多欄清單、中縮圖、大縮圖和原比例相片。Velo 會記住各資料夾的檢視模式。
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
- **切換磁碟機**。按 `Alt+D`，再按磁碟機代號，例如 `C`、`D` 或 `Z`。如要在新分頁開啟，請按住 `Shift` 再按代號。

#### 效率與旗艦工具
- **雙向原生拖放（Outlook、檔案總管與各程式）**：支援從經典 Outlook 郵件附件（`CFSTR_FILEDESCRIPTORW` / `FILECONTENTS` / `IStream` / `IStorage`）、Windows 檔案總管直接拖入 Velo，也支援從 Velo 直接拖出至 Outlook 或 Windows 檔案總管（原生 `SHDoDragDrop` + `IShellItemArray`）。
- **右鍵拖放選單與空白處拉框多選**：按住**滑鼠右鍵拖曳**檔案至任意資料夾或窗格，放開即彈出「複製至此 / 移動至此 / 解壓縮至此 / 解壓縮至同名資料夾」；於詳細資料、清單與縮圖模式空白處按住左鍵即可**拉框選取多檔**並支援邊緣自動捲動。
- **7-Zip 自動偵測＋內建純 Rust ZIP**：內建純 Rust UTF-8 ZIP 壓縮／解壓（防範 ZIP-Slip、NTFS ADS、保留裝置名與壓縮炸彈），並自動偵測本機或同資料夾的 `7z.exe`，免打包即可支援 `.7z`、`.rar`、`.tar`、`.gz`、`.xz`、`.iso`、`.cab`、`.zst`。
- **內建圖片轉檔縮放與 FFmpeg 影片轉檔**：
  - **圖片（免裝外部程式）**：純 Rust + Windows WIC 引擎，支援從 `HEIC`/`WebP`/`RAW` 與常見圖片批次轉為 `JPG`、`PNG`、`BMP`、`ICO`、`TIFF`（偵測到 `ffmpeg.exe` 時再解鎖 `WebP`/`AVIF`），提供比例縮放、90°/180°/270° 旋轉、水平／垂直翻轉、黑白灰階、透明底色填滿、`converted\` 子資料夾輸出與轉檔後回收原檔。
  - **影片（自動偵測 `ffmpeg.exe`）**：一鍵轉為 `MP4 (H.264)`、`MP4 (H.265/HEVC)`、`MKV`、`WebM (VP9)`、`MOV`、`GIF`，或抽取 `MP3` / `M4A` / `WAV` 音軌，支援畫質預設、解析度與 FPS 上限、靜音、`-c copy` 免重編極速轉封裝與時間片段裁切。
- **系統匣常駐、全域喚出快捷鍵與預設檔案管理員模式**：點擊 `X` 隱藏至右下角系統匣常駐（右鍵選單「結束 Velo」完整關閉，可於設定切換），支援自訂全域快捷鍵（如 `Alt+Shift+E`、`Ctrl+Alt+E`）從任意視窗秒喚 Velo 至前景（含單一實例 IPC），並提供免管理員權限、僅影響目前使用者的「設為 Windows 預設檔案管理員」一鍵開關與隨時還原總管按鈕。
- **雙窗格（`F3`）與左右資料夾比對（`Ctrl+D`）**：即時標記獨有／較新／較舊／大小不同，一鍵左右同步。
- **資料夾大小**。按 `Alt+M`，選取大小清單，查看本次掃描中最大的 2,048 個項目。若要在瀏覽時按大小排列主窗格，請按 `Ctrl+K` 並搜尋 Whale。
- **重複檔案**。按 `Ctrl+F`，選取重複檔案掃描器。Velo 會比對檔案大小和部分內容，再以 SHA-256 核對檔案。
- **檔案暫存架**。在選取項目上按右鍵，選取「加入暫存架」。收集不同資料夾的檔案後，即可一次複製、移動或回收。
- **屬性檢視器（`Alt+I`）**：右側面板顯示詳細中繼資料、彩色標籤、背景非同步文字快覽與按需 SHA-256 雜湊計算。
- **批次重新命名**：支援正規表達式、尋找取代與流水號，含快取即時預覽、衝突偵測與兩階段無損安全交換。
- **Windows 操作**。**BitLocker 加密 USB 偵測與一鍵原生解鎖**（`WM_DEVICECHANGE` 自動偵測插拔、免管理員權限、解鎖後自動開啟）、右鍵「開啟檔案方式…」、側邊欄 USB **安全退出裝置（Eject）**與磁碟內容、`Alt+Enter` 原生內容視窗、以系統管理員身分執行、在目前資料夾開啟 PowerShell 或 CMD、復原／重做（`Ctrl+Z`/`Y`）與 Git 分支顯示。

#### 外觀、多語系與內建快捷鍵圖解
- **6 套精選主題**：Velo Dark、Catppuccin Mocha、Tokyo Night、Nord、One Dark、Clean Light（同步 Windows 原生深／淺色標題列）。
- **4 國語言即時切換（`Ctrl+,`）**：繁體中文、English、简体中文、日本語。
- **快捷鍵說明**。按 `F1` 或 `?` 查看目前配置的快捷鍵。

### 常用快捷鍵速查

新安裝預設使用**精簡版**。從 0.6 升級時如沿用原有的 `velo.toml`，Velo 會保留**傳統版**。按 `Ctrl+,` 開啟設定，再到「系統整合」切換快捷鍵配置。

- 按住 `Alt` **0.5 秒**即可顯示按鍵提示。繼續按住 `Alt`，再按提示的按鍵。例如，按 `W` 可開啟工作區。放開 `Alt` 即可隱藏提示。
- 按 `F1` 或 `?` 查看快捷鍵。按 `Ctrl+K` 開啟指令面板，按名稱搜尋指令，例如「加入暫存架」或「PowerShell」。

#### 精簡版與傳統版

傳統版保留 0.6 的所有快捷鍵，並加入新快捷鍵。在傳統版按 `Alt+T` 可直接開啟 PowerShell。`Alt+S` 的功能視乎有沒有選取項目。

| 操作 | 精簡版 | 傳統版 |
| --- | --- | --- |
| 搜尋已開啟的分頁 | `Alt+A` | `Alt+A` 或 `Ctrl+Shift+A` |
| 儲存或開啟工作區 | `Alt+W` | `Alt+W` 或 `Ctrl+Shift+S` |
| 開啟網絡磁碟及伺服器 | `Alt+N` | `Alt+N` 或 `Ctrl+Shift+R` |
| 切換左右窗格 | `Tab` | `Tab` 或 `F6` |
| 切換磁碟機 | `Alt+D` | `Alt+D` 或 `Alt+F1` |
| 新增檔案 | `Ctrl+N` | `Ctrl+N` 或 `Ctrl+Alt+N` |
| 搜尋重複檔案 | `Ctrl+F` → 重複檔案 | 同左，或按 `Ctrl+Shift+F` |
| 開啟磁碟空間樹狀圖 | `Alt+M` | `Alt+M` 或 `Ctrl+Shift+M` |
| 按大小排列項目 | `Alt+M` → 大小清單 | 同左 |
| 切換主窗格的空間分析模式 | `Ctrl+K` → Whale | 亦可按 `Ctrl+Shift+W` |
| 開啟 PowerShell | `Alt+T` → PowerShell | `Alt+T` 或 `` Ctrl+` `` |
| 開啟命令提示字元 | `Alt+T` → CMD | `Alt+Shift+T` 或 `` Ctrl+Shift+` `` |
| 顯示或隱藏暫存架 | `Alt+S` | 沒有選取項目時按 `Alt+S` |
| 把選取項目加入暫存架 | 按右鍵 →「加入暫存架」 | 同左，或選取項目後按 `Alt+S` |
| 開啟指令面板 | `Ctrl+K` | `Ctrl+K` 或 `Ctrl+Shift+P` |
| 重做 | `Ctrl+Y` | `Ctrl+Y` 或 `Ctrl+Shift+Z` |

#### 兩個版本通用的快捷鍵

| 快捷鍵 | 操作 |
| --- | --- |
| `Alt+←` / `Alt+→` / `Alt+↑` | 返回上一頁、前往下一頁或返回上層資料夾 |
| `Enter` / `Backspace` | 開啟選取項目 / 沒有篩選條件時返回上層資料夾 |
| `Ctrl+L` | 編輯路徑。按 `Tab` 可補全資料夾名稱。 |
| `Ctrl+P` | 搜尋最愛或常用資料夾 |
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | 新增、關閉或重開分頁 |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 切換至下一個或上一個分頁 |
| `Alt+1` 至 `Alt+4` | 切換至首四個分頁之一 |
| `F3` | 切換單窗格或雙窗格 |
| `Ctrl+D` | 比對左右窗格的資料夾 |
| `Ctrl+1` 至 `Ctrl+5` 或 `Ctrl+滾輪` | 切換詳細資料、精簡清單、中縮圖、大縮圖和原比例相片 |
| `Ctrl+H` / `Alt+I` | 切換隱藏檔案的顯示狀態 / 開關屬性檢視器 |
| `F5` | 重新整理目前資料夾和磁碟機 |
| `Space` | 預覽檔案或瀏覽支援的壓縮檔 |
| 在檔案清單中輸入文字 / `Esc` | 篩選目前資料夾 / 清除篩選 |
| `Ctrl+F` | 搜尋目前資料夾及其子資料夾。在 ZIP 內只會篩選目前資料夾。 |
| `Ctrl+A` | 選取所有可見項目 |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | 複製、剪下或貼上檔案 |
| `Ctrl+Shift+N` / `F2` | 新增資料夾 / 重新命名選取項目 |
| `Delete` / `Shift+Delete` | 移至資源回收筒 / 要求確認永久刪除 |
| `Ctrl+Z` | 復原 |
| `Alt+Enter` | 開啟 Windows「內容」視窗 |

### 開啟另一個視窗

執行 `velo.exe --new-window` 開啟獨立視窗。同一個程式資料夾內的視窗會共用 `velo.toml`。Velo 使用隱藏的空白檔案 `velo.toml.lock` 協調寫入。程式結束後，請保留這個檔案。

每個視窗只儲存自己的變更。如兩個視窗更改同一項設定、同名項目或同一窗格的分頁，最後成功儲存的修改會生效。如需保留目前的分頁配置，請先儲存為具名工作區。儲存失敗時，Velo 會顯示警告並重試。請將程式放在可寫入的資料夾。儲存時會重排 TOML 內容，並移除註解。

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
