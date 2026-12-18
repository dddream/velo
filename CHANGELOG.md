# Changelog

<p align="center">
  <a href="#english"><strong>English</strong></a> ·
  <a href="#繁體中文"><strong>繁體中文</strong></a>
</p>

All notable changes to **Velo** are documented in this file.

---

<a id="english"></a>

## English

### [v0.7.1] — 2026-12-18

#### Keyboard shortcuts

- Velo uses one set of shortcuts for all installations. You can keep your `velo.toml`. The old aliases and layout selector have been removed.
- `Alt+T` opens a choice of PowerShell or CMD. `Alt+S` shows or hides the shelf, even with files selected. Right-click selected files and choose **Add to Shelf** to collect them.
- Press `F1` or `?` to see the [shortcut guide](README.md#keyboard-shortcuts) on one page without scrolling. Hold `Alt` for key hints or press `Ctrl+K` to search for a command.

#### Folder refresh

- Fixed file list flicker in frequently updated folders, including the Windows user folder. Velo keeps the current list visible until the new items are scanned and sorted.
- Velo combines repeated change notifications, keeps the selection on the same files and preserves thumbnails for unchanged items.

---

### [v0.7.0] — 2026-12-17

#### Keyboard shortcuts

- New installations use **Simple**. Upgrades from 0.6 with an existing `velo.toml` use **Classic**. Press `Ctrl+,` and select a layout under **System Integration**.
- Hold `Alt` for 0.5 seconds to see key hints. Press `F1` or `?` to open the shortcut guide. Use `Ctrl+K` to find a command by name.
- In both layouts, press `Alt+A` to find a tab, `Alt+W` to manage workspaces, `Alt+N` to open network connections and `Ctrl+N` to create a file. Use `Ctrl+F` to reach the duplicate finder and `Alt+M` to choose the size list from the treemap.
- In Simple, `Alt+T` offers PowerShell or CMD. `Alt+S` shows or hides the shelf, even with files selected. Right-click selected files and choose **Add to Shelf** to collect them.
- Classic keeps all 0.6 shortcuts alongside the new keys. `Alt+T` opens PowerShell directly. `Alt+S` adds selected items to the shelf. With no selection, it shows or hides the shelf.

[Compare the two layouts in v0.7.0](https://github.com/dddream/velo/blob/v0.7.0/README.md#keyboard-shortcuts)

---

### [v0.6.0] — 2026-12-17

#### New features

- Display photos at their original aspect ratios. Reuse eligible local thumbnails across sessions with an optional, size-limited disk cache.
- Explore logical file sizes in an interactive treemap. Browse 7z, RAR and ISO files in read-only mode with 7-Zip.
- Open Windows shares, map temporary drive letters and manage files on SFTP, FTP and explicit FTPS servers.
- Save and restore named dual-pane workspaces. Pin tabs, find a tab across panes, reopen closed tabs and search favorite or frequent folders.
- Browse ZIP folders and preview small UTF-8 text entries with the Space key. The viewer reads the archive in the background.
- Build an optional in-memory filename index for repeated searches. The panel identifies partial scans and observed changes.

#### Fixes

- Coordinate saves across windows. An unchanged window no longer overwrites settings that another window saved. Velo reports write errors and retries pending saves.
- Resolve relative launch paths in the sending process. An instance that is quitting declines new requests so a newly launched process can open the folder.
- Refresh the tray icon when the taskbar changes. Restore the window if Windows cannot recreate its icon. Handle tray menu callbacks safely during shutdown.

#### Compatibility

- The unencrypted thumbnail cache is off by default. Enable it in Settings. Mapped and remote drives are excluded.
- 7z, RAR and ISO browsing requires 7-Zip. SFTP requires a compatible curl, such as the one included with Git for Windows. Plain FTP sends credentials and data without encryption.

---

### [v0.5.2] — 2026-12-17

#### Added
- **New Embedded Multi-Resolution `velo.exe` App Icon (Zero External Build Dependencies)**:
  - Designed the new **"Velocity Folder-Wing"** procedural SDF icon (`src/app_icon_art.rs`) with 4×4 supersampled anti-aliasing and shared it across the embedded executable icon, window icon, and DPI-exact system tray icon.
  - Added a zero-dependency pure-Rust `build.rs` icon resource generator that embeds all 7 standard Windows icon resolutions (`16 / 24 / 32 / 48 / 64 / 128 / 256` px) directly into `velo.exe` (via native Win32 `.res` for MSVC `link.exe` and COFF `.rsrc` object for GNU `ld.lld`), so Explorer, shortcuts, Taskbar, titlebar, and System Tray all display the crisp new icon.
- **System Tray Icon & Close-to-Tray (`X` Hides to Tray)**:
  - Clicking the window close button (`X` or `Alt+F4`) now saves config and hides Velo to the Windows System Tray instead of exiting (enabled by default, configurable in **Settings → System Integration**).
  - Left-clicking / double-clicking the tray icon, pressing the Global Summon Hotkey, or relaunching `velo.exe` (without `--new-window`) immediately wakes and restores the existing Velo window to the foreground.
  - Right-clicking the tray icon opens a localized native Win32 menu (**Show Velo** / **Quit Velo**); selecting **Quit Velo** removes the tray icon, saves `velo.toml`, cleanly wakes the hidden event loop with zero visual flash, and exits completely.
  - Automatically re-registers the tray icon after `explorer.exe` restarts (`TaskbarCreated`) and responds cleanly to Windows logoff/shutdown (`WM_QUERYENDSESSION` / `WM_ENDSESSION`).

---

### [v0.5.1] — 2026-12-16

#### Added
- **BitLocker USB & Encrypted Drive Support (Zero Admin Required)**:
  - Automatic detection of locked BitLocker volumes via Win32 `FVE_E_LOCKED_VOLUME` (`0x80310000`) and Windows Shell `System.Volume.BitLockerProtection == 6`.
  - Golden padlock icon and **"BitLocker Locked · Click to unlock"** indicator in the Sidebar, Quick Drive Switcher (`Alt+D`), and locked folder pane.
  - 1-click native Windows BitLocker unlock (`bdeunlock.exe` / `unlock-bde` verb) with automatic background unlock monitoring that refreshes capacity and opens the drive the instant unlocking completes.
  - Supports locked BitLocker drive roots launched via Windows Default File Manager IPC and safe USB Eject while locked.
- **Automatic USB Hot-Plug Detection**: Receives native Windows `WM_DEVICECHANGE` (`DBT_DEVICEARRIVAL`, `DBT_DEVICEREMOVECOMPLETE`, `DBT_DEVNODES_CHANGED`) via a hidden tool window so plugging in, unplugging, or unlocking USB drives refreshes the sidebar instantly without pressing `F5`.
- **Staged Output Publishing (`StagedOutput`)**: Atomic staged writes with automatic cleanup on error or cancellation for file copies, built-in image conversion, and external 7-Zip / FFmpeg outputs.
- **Stricter CI & Release Safeguards**: Added Rust 1.88 minimum version check, `cargo fmt --check`, `cargo clippy --all-targets`, and release tag/version verification against `Cargo.toml` and `main`.

#### Improved & Fixed
- **Zero-Race File Integrity & Handle-Locked Operations**:
  - Added `MoveFileExW(..., 0)` non-replacing rename (`rename_no_replace`) to eliminate check-then-replace races while preserving case-only renames.
  - Duplicate File Finder cleanup now re-verifies SHA-256 and recycles directly through the open `FILE_SHARE_READ` handle via `SetFileInformationByHandle(FileRenameInfo)` (zero TOCTOU window).
  - Cross-volume copy-and-delete moves now preserve file modification timestamps (fixing reverse-sync false positives in Folder Diff) and unlink the verified source directly through its open handle via `FileDispositionInfo` (including read-only files).
  - File identity checks via Win32 `FileIdInfo` / `BY_HANDLE_FILE_INFORMATION` prevent same-file aliasing overwrites and guard delayed conflict confirmations.
  - Added `UndoEntry::Unavailable` barriers after overwriting or cross-volume moves, step-accurate merged-folder Undo/Redo (`MoveStep`), and atomic rollback/retry on partial `FastRecycle` Undo/Redo failures.
- **Non-Blocking Navigation & Streaming Archive I/O**:
  - Moved directory navigation checks, Omnibar `Tab` path completion, and `.git/HEAD` branch detection off the UI thread so disconnected network shares never stall the UI.
  - Rewrote built-in ZIP compression/extraction to stream directly from disk (no full-archive RAM buffering) while keeping strict ZIP-Slip, ADS, reserved-name, and size caps.
  - Preserved alpha transparency when converting PNGs to grayscale and surfaced partial/warning failures cleanly for 7-Zip and FFmpeg.
  - Folder Diff now clearly marks matching folder names as unexamined instead of identical and requires matching completed scans before enabling 1-click sync.

---

### [v0.5.0] — 2026-12-15

#### Added
- **Bidirectional Drag & Drop (Outlook & Windows Explorer)**:
  - Drag email attachments and `.msg` virtual files **into** Velo from Classic Outlook (`IDropTarget` with `CFSTR_FILEDESCRIPTORW`, `FILECONTENTS`, `IStream`, `HGLOBAL`, and `IStorage`), Windows Explorer, and browsers.
  - Drag files **out of** Velo directly into **Windows Explorer**, **Outlook**, and other apps via native `SHDoDragDrop` + `IShellItemArray`.
- **Right-Drag Drop Action Menu & Rubber-Band Marquee Multi-Select**:
  - Right-click-drag files onto any folder, drive, favorite, or pane for an Explorer-style menu (`Copy Here`, `Move Here`, `Extract Here`, `Extract to Folder`).
  - Click-drag on empty space (with smooth edge auto-scroll) to marquee-select multiple items in Details, Compact List, and Thumbnail views.
- **7-Zip Auto-Detection + Media Conversion Suite**:
  - Auto-detects system or portable `7z.exe` to extract `.7z`, `.rar`, `.tar`, `.gz`, `.xz`, `.iso`, `.cab`, `.zst` and compress to `.7z` / `.zip`.
  - Built-in pure-Rust + Windows WIC **Image Converter & Batch Resizer** (`JPG`, `PNG`, `BMP`, `ICO`, `TIFF`, plus `WebP`/`AVIF` with FFmpeg; accepts `HEIC`/`WebP`/`RAW` inputs; supports presets, aspect ratio, 90°/180°/270° rotation, H/V flip, grayscale, alpha fill, `converted\` subfolder, and recycle-originals).
  - Auto-detected **FFmpeg Video Converter** (`MP4 H.264/HEVC`, `MKV`, `WebM VP9`, `MOV`, `GIF`, `MP3`, `M4A`, `WAV`, quality tiers, resolution/FPS limits, mute, lossless `-c copy` remux, and time trimming).
- **System Integration & Windows Explorer Parity**:
  - Configurable **Global Summon Hotkey** (`Alt+Shift+E`, `Ctrl+Alt+E`, etc.) with single-instance `WM_COPYDATA` IPC.
  - Per-user (no Admin required) **"Set as Windows Default File Manager"** toggle in Settings (`Ctrl+,`) with 1-click restore to Windows Explorer.
  - Context menu **`Open With…`** picker and Sidebar Drive context menu with **USB Safely Eject** (`FSCTL_LOCK_VOLUME` / `IOCTL_STORAGE_EJECT_MEDIA`) and Drive Properties.
  - Instant **2-stage drive enumeration** (local drives appear in < 0.5 ms; offline NAS/VPN shares are probed on isolated threads and never hide local drives).
  - Fixed-height 26 px top progress strip (replaced auto-popup task queue drawer and eliminated layout shifts).
  - Renamed portable config file from `config.toml` to `velo.toml` to prevent collisions with other portable apps.
  - GitHub Actions CI, automated cloud MSVC releases with `SHA256SUMS.txt` and **GitHub Build Provenance Attestation**, plus `SECURITY.md` and `CODE_SIGNING_POLICY.md`.

#### Improved & Fixed
- **Whale Mode Persistence**: Kept Whale Space Analyzer (`Ctrl+Shift+W`) active across folder and tab navigation until explicitly toggled off.
- **Zero-Hang Large Deletion**: Eliminated UI freezes during large/long-path deletions and switched non-recycle volumes (USB/network drives) to safe native confirmation instead of silent bypass.
- **Full-Codebase Stability, FFI Safety & Speed Audit**:
  - Hardened `ReadDirectoryChangesW` overlapped cancellation/free ordering, DWORD/8-byte Win32 buffer alignment, paired `OleInitialize`/`OleUninitialize` RAII guards, non-blocking 7-Zip/FFmpeg CLI execution (`-y -p`, null stdin), atomic `velo.toml` saves with `.bak` recovery, and poison-safe locks.
  - Downscaled high-megapixel JPEGs *before* applying EXIF orientation (up to 300× less RAM/CPU on 48 MP photos), cached view/selection totals, deferred context-menu construction, and throttled large streaming-scan rebuilds.

---

### [v0.4.0] — 2026-12-14

#### Initial Public Release
- **Single-File Portable Windows File Manager** built in Rust + `egui` (`eframe`), zero installers, zero external DLLs.
- **Native Win32 I/O Core**: Batched `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH`) directory scanning, overlapped `ReadDirectoryChangesW` live file watching, off-thread sorting/filtering, Yazi-style LRU `DirCache` with 120 ms lookahead preloading, O(1) NTFS `$Recycle.Bin` (`$R`/`$I` v2), and multi-threaded Fast Permanent Delete (`Shift+Del`).
- **4 Virtualized View Modes (`Ctrl+1`–`4` & `Ctrl+Wheel`)** with per-folder view memory: Details, Compact Multi-Column List, Medium Thumbnails, and Large Thumbnails.
- **Dual-Pool Async Thumbnail Engine**:
  - Pure-Rust SIMD image decoding (`JPG` with EXIF auto-orientation, `PNG`, `BMP`, `ICO`, `TIFF`, `TGA`) + Windows WIC (`HEIC`/`HEIF`, `WebP`, `AVIF`, `GIF`, camera `RAW`).
  - Built-in pure-Rust **3D Model Studio Renderer** (`.stl`, `.obj`, `.ply`, `.glb`) with Z-buffer shading and Z-up auto-correction.
  - Isolated STA Shell thumbnail workers for video keyframes (`.mp4`, `.mkv`, `.mov`, `.avi`, `.wmv`, `.webm`, etc.), `.fbx`, `.3mf`, `.blend`, `.gltf`, and `.pdf`.
- **Spacebar Quick Look (`Space`)**: Instant lightbox for images (`←`/`→` zero-latency flipping + next-image preload, zoom/pan), interactive 360° mouse-drag 3D orbit, and text/code preview.
- **Power Workflows**: Dual-Pane (`F3`), Live Folder Diff (`Ctrl+D`), Whale Space Analyzer (`Ctrl+Shift+W`), 3-Stage Duplicate File Finder (`Ctrl+Shift+F`), File Shelf (`Alt+S`), File Inspector (`Alt+I` with Color Tags & SHA-256), Batch Rename (Regex + numbering + 2-phase cycle swap), built-in pure-Rust ZIP, Omnibar (`Ctrl+L`), Command Palette (`Ctrl+K`), Quick Drive Switcher (`Alt+D`), custom tab names, PowerShell/CMD launchers (`Ctrl+\`` / `Ctrl+Shift+\``), Undo/Redo (`Ctrl+Z`/`Ctrl+Y`), and `.git/HEAD` branch badge.
- **6 Themes & 4 Live Languages** (English, 繁體中文, 简体中文, 日本語) + built-in GPU-rendered **Visual Hotkey Cheat Sheet (`Shift + /` or `?`)**.

---

<a id="繁體中文"></a>

## 繁體中文

本文件記錄 **Velo** 每個版本的新增功能、效能優化與重要修復。

### [v0.7.1] — 2026-12-18

#### 快捷鍵

- Velo 統一使用一套快捷鍵。可以繼續使用原有的 `velo.toml`。已移除舊版替代按鍵和配置選項。
- 按 `Alt+T` 可選擇 PowerShell 或 CMD。即使已選取檔案，按 `Alt+S` 也只會顯示或隱藏暫存架。要加入檔案，請在選取項目上按右鍵，再選「加入暫存架」。
- 按 `F1` 或 `?` 即可在一頁內查看[快捷鍵速查表](README.md#常用快捷鍵速查)，無須捲動。按住 `Alt` 可顯示按鍵提示。按 `Ctrl+K` 可搜尋指令。

#### 資料夾更新

- 修正檔案清單在 Windows 使用者資料夾等頻繁更新的目錄中閃爍的問題。Velo 會保留目前清單，直至新清單完成掃描及排序。
- Velo 會合併重複的變更通知，保留已選取的檔案及未變更項目的縮圖。

---

### [v0.7.0] — 2026-12-17

#### 快捷鍵

- 新安裝預設使用**精簡版**。從 0.6 升級時，如沿用原有的 `velo.toml`，Velo 會保留**傳統版**。按 `Ctrl+,` 開啟設定，再到「系統整合」切換快捷鍵配置。
- 按住 `Alt` 0.5 秒可顯示按鍵提示。按 `F1` 或 `?` 查看快捷鍵。按 `Ctrl+K` 開啟指令面板，按名稱搜尋指令。
- 兩版都可按 `Alt+A` 搜尋分頁、`Alt+W` 管理工作區、`Alt+N` 開啟網絡連線及 `Ctrl+N` 新增檔案。按 `Ctrl+F` 可選取重複檔案掃描器。按 `Alt+M` 可從樹狀圖切換至大小清單。
- 精簡版按 `Alt+T` 可選取 PowerShell 或 CMD。即使已選取檔案，`Alt+S` 也只會顯示或隱藏暫存架。如要加入檔案，請在選取項目上按右鍵，再選取「加入暫存架」。
- 傳統版保留 0.6 的所有快捷鍵，並加入新快捷鍵。按 `Alt+T` 可直接開啟 PowerShell。按 `Alt+S` 可將選取項目加入暫存架。沒有選取項目時，按 `Alt+S` 可顯示或隱藏暫存架。

[查看 v0.7.0 的兩版快捷鍵對照表](https://github.com/dddream/velo/blob/v0.7.0/README.md#常用快捷鍵速查)

---

### [v0.6.0] — 2026-12-17

#### 新增功能

- 按原比例排列相片。可選擇開啟設有容量上限的本機縮圖磁碟快取。
- 使用互動樹狀圖分析檔案大小。可透過 7-Zip 唯讀瀏覽 7z、RAR 和 ISO。
- 開啟 Windows 共用資料夾及臨時對應網絡磁碟機。支援管理 SFTP、FTP 和顯式 FTPS 伺服器上的檔案。
- 儲存及開啟具名雙窗工作區。支援固定分頁、跨窗搜尋分頁、重開分頁，以及搜尋常用資料夾和最愛。
- 按空白鍵瀏覽 ZIP 資料夾及預覽小型 UTF-8 文字檔。程式會在背景讀取壓縮檔。
- 可選擇建立記憶體檔名索引，加快重複搜尋。介面會提示索引收錄不完整，或偵測到檔案變更。

#### 修正

- 多個視窗會協調寫入設定。沒有更改設定的視窗會保留其他視窗已儲存的修改。儲存失敗時，Velo 會顯示錯誤並重試。
- 在傳送前解析相對路徑。正在結束的 Velo 會拒絕接收新的開啟要求，讓新程序開啟指定的資料夾。
- 工作列變更時更新系統匣圖示。如 Windows 無法重建圖示，Velo 會恢復視窗。修正系統匣選單在程式結束時可能存取已釋放資料的問題。

#### 使用注意事項

- 縮圖快取未加密，預設關閉。可在設定中啟用。快取會略過網絡磁碟機及遠端檔案。
- 瀏覽 7z、RAR 和 ISO 需要 7-Zip。SFTP 需要支援此協定的 curl，可使用 Git for Windows 所附的版本。一般 FTP 以明文傳送帳戶、密碼和檔案。

---

### [v0.5.2] — 2026-12-17

#### 新增功能
- **全新內嵌多解析度 `velo.exe` 應用程式圖示（零外部建置依賴）**：
  - 全新設計「極速資料夾飛翼（Velocity Folder-Wing）」向量圖示（`src/app_icon_art.rs`，4×4 超採樣反鋸齒），同步應用於執行檔、視窗標題列與 DPI 原生尺寸的系統匣圖示。
  - 新增純 Rust 無外部工具依賴的 `build.rs` 資源生成器，將 `16 / 24 / 32 / 48 / 64 / 128 / 256` px 七種尺寸直接嵌入 `velo.exe`（MSVC 使用原生 Win32 `.res`、GNU 使用 COFF `.rsrc` 物件檔），檔案總管、桌面捷徑、工作列與系統匣皆顯示一致清晰的新圖示。
- **系統匣常駐與點擊 `X` 隱藏至系統匣**：
  - 按下視窗關閉鈕（`X` 或 `Alt+F4`）時會自動儲存設定並隱藏至右下角系統匣，不再直接結束程式（預設啟用，可於「設定 → 系統整合」隨時切換）。
  - 單擊／雙擊系統匣圖示、按全域呼叫快捷鍵，或再次啟動 `velo.exe`（未帶 `--new-window`）皆會直接喚醒原本的視窗至最前景。
  - 在系統匣圖示上按**右鍵**開啟多語系原生選單（**顯示 Velo**／**結束 Velo**），點擊「結束 Velo」即刻移除圖示、保存 `velo.toml` 並零閃爍完整關閉行程。
  - 支援 `explorer.exe` 重啟後自動復原系統匣圖示（`TaskbarCreated`），以及 Windows 關機／登出時乾淨退出（`WM_QUERYENDSESSION` / `WM_ENDSESSION`）。

---

### [v0.5.1] — 2026-12-16

#### 新增功能
- **BitLocker 加密 USB 與磁碟機完整支援（免管理員權限）**：
  - 雙重偵測 Win32 `FVE_E_LOCKED_VOLUME`（`0x80310000`）與 Windows Shell `System.Volume.BitLockerProtection == 6`，準確辨識已鎖定的 BitLocker 磁碟機。
  - 側邊欄、快速切碟（`Alt+D`）與檔案窗格均顯示**金色鎖頭圖示**與「BitLocker 已鎖定 · 點擊解鎖」狀態提示。
  - 點擊鎖定磁碟（或右鍵「解鎖 BitLocker 磁碟機…」、網址列輸入磁碟代號）即喚起 Windows 原生 `bdeunlock.exe` 解鎖視窗；密碼輸入解鎖完成後，Velo 會**自動更新容量條並開啟該磁碟**。
  - 支援設為 Windows 預設檔案管理員時直接處理鎖定中的 BitLocker 磁碟根目錄，鎖定狀態下亦可正常安全退出（Eject）。
- **USB 熱插拔自動偵測**：透過隱藏頂層視窗接收 Windows 原生 `WM_DEVICECHANGE` 廣播（插入、拔除與解鎖事件），插入或拔除 USB 隨身碟時側邊欄立刻自動更新，免手動按 `F5`。
- **暫存檔原子發佈機制（`StagedOutput`）**：檔案複製、內建圖片轉檔與外部 7-Zip / FFmpeg 輸出全面改採暫存寫入＋原子發佈，失敗或取消自動清理殘檔。
- **更嚴格的 CI 與發佈防護**：CI 新增 Rust 1.88 最低版本檢查、`cargo fmt --check`、`cargo clippy --all-targets`，發佈流程嚴格核對 Tag、Commit 與 `Cargo.toml` 版號一致。

#### 優化與修復
- **檔案操作零競態與 Handle 鎖定保護**：
  - 新增 `MoveFileExW(..., 0)` 非覆蓋重命名（`rename_no_replace`），根除檢查與替換之間的時間差競態，同時完整支援僅變更大小寫的重命名。
  - 重複檔案清理在驗證 SHA-256 後，**不釋放檔案鎖定**即透過 `SetFileInformationByHandle(FileRenameInfo)` 直接移入 `$Recycle.Bin`，零替換空窗期。
  - 跨磁碟「複製後刪除」搬移保留原始檔案修改時間（解決資料夾比對誤判為較新的問題），並直接透過已驗證的開啟中 handle 以 `FileDispositionInfo` 刪除來源（支援唯讀檔）。
  - 透過 Win32 `FileIdInfo` / `BY_HANDLE_FILE_INFORMATION` 比對真實檔案 ID，避免別名／目錄連結導致同檔誤覆蓋，並於延遲確認覆蓋時二次驗證目標未被更換。
  - 覆蓋或跨磁碟搬移後加入 `UndoEntry::Unavailable` 復原屏障（防止 `Ctrl+Z` 誤復原更早的無關操作），支援合併資料夾精準步驟復原（`MoveStep`），以及回收筒批次復原／重做中途遇阻時自動回滾並保持可重試。
- **非同步防卡頓與串流壓縮解壓**：
  - 目錄導覽檢查、網址列 `Tab` 路徑補全與 `.git/HEAD` 分支讀取全面移至背景執行緒，斷線網路磁碟不再卡住介面。
  - 內建 ZIP 壓縮與解壓改為純串流讀寫（不再把整個大壓縮檔一次讀入記憶體），保留嚴格的 ZIP-Slip、NTFS ADS、保留裝置名與解壓大小上限保護。
  - PNG 轉灰階完整保留透明通道，7-Zip / FFmpeg 警告或中止不再誤報成功。
  - 雙窗格差異比對將同名資料夾明確標記為「未深入比對」而非「相同」，並確保左右兩側為最新完整掃描後才啟用一鍵同步。

---

### [v0.5.0] — 2026-12-15

#### 新增功能
- **雙向原生拖放（Outlook 與 Windows 檔案總管）**：
  - 支援從經典 Outlook 郵件附件與 `.msg`（`IDropTarget` 完整實作 `CFSTR_FILEDESCRIPTORW`、`FILECONTENTS`、`IStream`、`HGLOBAL`、`IStorage`）、Windows 檔案總管及瀏覽器直接拖入 Velo。
  - 支援從 Velo 直接拖出檔案至 **Windows 檔案總管**、**Outlook** 與其他應用程式（原生 `SHDoDragDrop` + `IShellItemArray`）。
- **右鍵拖放動作選單與空白處拉框多選**：
  - 按住滑鼠右鍵拖曳至資料夾、磁碟、最愛或窗格，放開即彈出「複製至此 / 移動至此 / 解壓縮至此 / 解壓縮至同名資料夾」。
  - 在詳細資料、精簡清單與縮圖模式空白處按住左鍵拖曳即可拉框多選（附邊緣自動捲動）。
- **7-Zip 自動偵測＋內建圖片／FFmpeg 影片轉檔**：
  - 自動偵測本機或同層 `7z.exe`，免打包支援 `.7z`、`.rar`、`.tar`、`.gz`、`.xz`、`.iso`、`.cab`、`.zst` 解壓及 `.7z`/`.zip` 壓縮。
  - 內建純 Rust + Windows WIC **圖片轉檔與批次縮放**（免外部程式即可轉 `JPG`/`PNG`/`BMP`/`ICO`/`TIFF`，偵測到 FFmpeg 解鎖 `WebP`/`AVIF`；支援 `HEIC`/`WebP`/`RAW` 來源、比例縮放、旋轉、翻轉、灰階、透明底色填滿、`converted\` 子資料夾與回收原檔）。
  - 自動偵測 `ffmpeg.exe` 進行**影片轉檔**（`MP4 H.264/HEVC`、`MKV`、`WebM VP9`、`MOV`、`GIF`、`MP3`/`M4A`/`WAV`、畫質／解析度／FPS 上限、靜音、`-c copy` 極速無損轉封裝、時間裁切）。
- **系統整合與總管補齊**：
  - 設定內建**全域喚出快速鍵**（支援單一實例 `WM_COPYDATA` IPC，從任意視窗秒喚 Velo 至前景）。
  - 免管理員權限、僅限目前使用者的「**設為 Windows 預設檔案管理員**」一鍵開關與隨時還原總管。
  - 右鍵新增「**開啟檔案方式…**」、側邊欄磁碟機右鍵新增 **USB 安全退出（Eject）** 與磁碟內容。
  - 改採**兩階段秒出磁碟機列舉**（本機磁碟 < 0.5 ms 立即顯示，斷線 NAS/VPN 獨立執行緒偵測絕不拖慢）。
  - 頂部固定保留 26 px 纖細進度條（取代彈窗佇列且完全消除介面上下抖動）。
  - 可攜設定檔由 `config.toml` 更名為 `velo.toml`，避免與其他可攜程式衝突。
  - 建立 GitHub Actions CI、雲端 MSVC Release（附 `SHA256SUMS.txt` 與 **GitHub Build Provenance 來源證明**）、`SECURITY.md` 與 `CODE_SIGNING_POLICY.md`。

#### 優化與修復
- **Whale 模式持續生效**：修正 `Ctrl+Shift+W` 進入下層資料夾後失效的問題，持續保持啟用直到再次關閉。
- **大型刪檔不卡死**：消除刪除大型／長路徑檔案時介面無回應問題，外接碟／網路磁碟改採安全原生確認視窗避免誤刪。
- **全程式穩定性、FFI 記憶體安全與速度大健檢**：
  - 修復 `ReadDirectoryChangesW` 結束前未等待取消完成的潛在崩潰、修正 Win32 結構對齊、補齊 `OleInitialize`/`OleUninitialize` RAII 配對、修復 7-Zip 遇加密檔卡死（`-y -p` 與空 stdin）、`velo.toml` 改原子寫入並自動備份損毀檔（`.bak`）。
  - 高像素 JPG 縮圖改為**先縮放再套用 EXIF 旋轉**（48MP 照片省下最高 300 倍記憶體與 CPU），快取檢視統計、延遲建立右鍵選單並節流大目錄串流重排。

---

### [v0.4.0] — 2026-12-14

#### 首次公開發佈
- **單檔免安裝 Windows 極速檔案管理員**：以 Rust + `egui`（`eframe`）打造，單一執行檔、零安裝程序、零外部 DLL。
- **Win32 原生極速 I/O 引擎**：`FindFirstFileExW`（`FIND_FIRST_EX_LARGE_FETCH`）非同步批次掃描、`ReadDirectoryChangesW` 即時監控、背景執行緒排序篩選、Yazi 風格 LRU 目錄快取與 120 ms 預載、O(1) NTFS `$Recycle.Bin`（`$R`/`$I` v2）極速回收，以及多執行緒極速永久刪除（`Shift+Del`）。
- **4 種虛擬化檢視模式（`Ctrl+1`–`4` / `Ctrl+滾輪`）與分資料夾記憶**：詳細資料、精簡多欄清單、中縮圖、大縮圖。
- **雙執行緒池非同步縮圖引擎**：
  - 純 Rust SIMD 圖片解碼（含 JPG EXIF 自動轉正）＋ Windows WIC 原生解碼（iPhone `HEIC`/`HEIF`、`WebP`、`AVIF`、`GIF` 與相機 `RAW`）。
  - 內建純 Rust **3D 模型棚燈渲染器**（`.stl`、`.obj`、`.ply`、`.glb`，支援 Z-Buffer 與自動 Z-up 站正）。
  - 獨立 STA 影片與系統縮圖執行緒池（`.mp4`、`.mkv`、`.mov`、`.avi`、`.wmv`、`.webm`、`.fbx`、`.3mf`、`.blend`、`.gltf`、`.pdf`）。
- **空白鍵瞬時快覽（`Space`）**：圖片／漫畫零延遲 `←`/`→` 翻頁與預載、3D 模型滑鼠拖曳 360° 旋轉、純文字與程式碼預覽。
- **旗艦效率工具**：雙窗格（`F3`）、左右資料夾差異比對（`Ctrl+D`）、Whale 空間分析模式（`Ctrl+Shift+W`）、三階段重複檔案掃描（`Ctrl+Shift+F`）、檔案暫存架 Shelf（`Alt+S`）、屬性檢視器（`Alt+I` 含彩色標籤與 SHA-256）、批次重新命名（Regex＋流水號＋兩階段安全交換）、內建純 Rust ZIP、萬能網址列（`Ctrl+L`）、指令面板（`Ctrl+K`）、秒切磁碟機（`Alt+D`）、自訂分頁名稱、PowerShell/CMD 秒開（`Ctrl+\`` / `Ctrl+Shift+\``）、復原／重做（`Ctrl+Z`/`Ctrl+Y`）與 Git 分支標記。
- **6 套主題與 4 國語言即時切換**（繁體中文、English、简体中文、日本語）＋ 內建 GPU 繪製**視覺化快捷鍵速查圖表（`Shift + /` 或 `?`）**。
