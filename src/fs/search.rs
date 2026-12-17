use crate::model::{split_extension, FileKind};
use crate::win::{filetime_to_local_string, from_wide_null, to_long_win_path};
use crossbeam_channel::Sender;
use eframe::egui;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::cell::RefCell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
};

thread_local! {
    static SEARCH_MATCHER: RefCell<(Matcher, Vec<char>)> = RefCell::new((
        Matcher::new(Config::DEFAULT.match_paths()),
        Vec::with_capacity(256),
    ));
}

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub root: PathBuf,
    pub text: String,
    pub ext_filter: String, // e.g. "rs,toml" or "png"
    pub min_size_kb: Option<u64>,
    pub include_hidden: bool,
    pub fuzzy: bool,
    pub max_results: usize,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub name: String,
    pub path: PathBuf,
    pub parent_display: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_str: String,
    pub kind: FileKind,
    pub score: u32,
}

// Separate budgets for records and UTF-8 text. Child directories waiting to
// be visited are stored as row numbers, never as a second copy of every path.
pub const INDEX_LIMIT: usize = 250_000;
pub const INDEX_TEXT_MIB: usize = 24;

#[derive(Clone, Copy)]
struct FileInfo {
    is_dir: bool,
    size: u64,
    modified: FILETIME,
}

struct IndexRow {
    parent: Range<usize>,
    name: Range<usize>,
    info: FileInfo,
}

pub struct NameIndex {
    root: PathBuf,
    include_hidden: bool,
    text: String,
    rows: Vec<IndexRow>,
    pub limited: bool,
    pub unreadable: usize,
    pub created: Instant,
}

impl NameIndex {
    fn new(root: PathBuf, include_hidden: bool) -> Self {
        Self {
            root,
            include_hidden,
            rows: Vec::new(),
            text: String::new(),
            limited: false,
            unreadable: 0,
            created: Instant::now(),
        }
    }

    pub fn covers(&self, root: &Path, include_hidden: bool) -> bool {
        self.root == root && self.include_hidden == include_hidden
    }

    pub fn entry_count(&self) -> usize {
        self.rows.len()
    }

    // Store the parent once per directory. Clearing a snapshot drops two
    // contiguous buffers, not hundreds of thousands of individual allocations.
    fn append(
        &mut self,
        parent: &str,
        parent_range: &mut Option<Range<usize>>,
        name: &str,
        info: FileInfo,
        (max_rows, max_bytes): (usize, usize),
    ) -> bool {
        let parent_bytes = if parent_range.is_some() {
            0
        } else {
            parent.len()
        };
        if self.rows.len() >= max_rows || self.text.len() + parent_bytes + name.len() > max_bytes {
            self.limited = true;
            return false;
        }
        let parent = parent_range.get_or_insert_with(|| {
            let start = self.text.len();
            self.text.push_str(parent);
            start..self.text.len()
        });
        let start = self.text.len();
        self.text.push_str(name);
        self.rows.push(IndexRow {
            parent: parent.clone(),
            name: start..self.text.len(),
            info,
        });
        true
    }
}

pub enum SearchSource {
    Live,
    Build,
    Snapshot(Arc<NameIndex>),
}

pub enum SearchEvent {
    Batch {
        search_id: u64,
        hits: Vec<SearchHit>,
        scanned: u64,
    },
    Progress {
        search_id: u64,
        scanned: u64,
    },
    Ready {
        search_id: u64,
        index: Arc<NameIndex>,
    },
    Failed {
        search_id: u64,
        message: String,
    },
    Finished {
        search_id: u64,
        scanned: u64,
        elapsed_ms: f64,
        truncated: bool,
        unreadable: usize,
    },
}

pub fn spawn_search(
    search_id: u64,
    query: SearchQuery,
    source: SearchSource,
    cancel: Arc<AtomicBool>,
    tx: Sender<SearchEvent>,
    ctx: egui::Context,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("velo-search".to_string())
        .spawn(move || {
            let start = Instant::now();
            let sc = SearchContext {
                search_id,
                filter: SearchFilter::new(&query),
                include_hidden: query.include_hidden,
                max_results: query.max_results.max(1) as u64,
                cancel,
                scanned: AtomicU64::new(0),
                found_count: AtomicU64::new(0),
                truncated: AtomicBool::new(false),
                last_progress: Mutex::new(Instant::now()),
                tx,
                ctx,
            };

            let result = match source {
                SearchSource::Build => {
                    build_index(&sc, query.root).map(|index| SearchEvent::Ready {
                        search_id,
                        index: Arc::new(index),
                    })
                }
                SearchSource::Snapshot(index) => {
                    if !index.covers(&query.root, query.include_hidden) {
                        Err(std::io::ErrorKind::InvalidInput.into())
                    } else {
                        search_index(&sc, &index);
                        Ok(sc.finished(start, 0))
                    }
                }
                SearchSource::Live => {
                    let unreadable = AtomicUsize::new(0);
                    rayon::scope(|scope| walk_dir_parallel(scope, query.root, &sc, &unreadable))
                        .map(|()| sc.finished(start, unreadable.load(Ordering::Relaxed)))
                }
            };
            if !sc.cancel.load(Ordering::Relaxed) {
                sc.send(result.unwrap_or_else(|err| SearchEvent::Failed {
                    search_id,
                    message: err.to_string(),
                }));
            }
        })?;
    Ok(())
}

struct SearchContext {
    search_id: u64,
    filter: SearchFilter,
    include_hidden: bool,
    max_results: u64,
    cancel: Arc<AtomicBool>,
    scanned: AtomicU64,
    found_count: AtomicU64,
    truncated: AtomicBool,
    last_progress: Mutex<Instant>,
    tx: Sender<SearchEvent>,
    ctx: egui::Context,
}

impl SearchContext {
    fn send(&self, event: SearchEvent) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }

    fn finished(&self, start: Instant, unreadable: usize) -> SearchEvent {
        SearchEvent::Finished {
            search_id: self.search_id,
            scanned: self.scanned.load(Ordering::Relaxed),
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
            truncated: self.truncated.load(Ordering::Relaxed),
            unreadable,
        }
    }

    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.truncated.load(Ordering::Relaxed)
    }

    fn report(&self, count: u64, hits: Vec<SearchHit>) {
        let scanned = self.scanned.fetch_add(count, Ordering::Relaxed) + count;
        if !hits.is_empty() {
            self.send(SearchEvent::Batch {
                search_id: self.search_id,
                hits,
                scanned,
            });
        } else if let Ok(mut last) = self.last_progress.try_lock() {
            if last.elapsed() >= Duration::from_millis(90) {
                *last = Instant::now();
                self.send(SearchEvent::Progress {
                    search_id: self.search_id,
                    scanned,
                });
            }
        }
    }

    fn match_entry(&self, parent: &Path, name: &str, info: FileInfo, hits: &mut Vec<SearchHit>) {
        let Some(score) = self.filter.score(name, info) else {
            return;
        };
        if self.found_count.fetch_add(1, Ordering::Relaxed) >= self.max_results {
            self.truncated.store(true, Ordering::Relaxed);
            return;
        }
        let (_, modified_str) = filetime_to_local_string(info.modified);
        hits.push(SearchHit {
            name: name.to_owned(),
            path: parent.join(name),
            parent_display: parent.to_string_lossy().into_owned(),
            is_dir: info.is_dir,
            size: info.size,
            modified_str,
            kind: FileKind::from_ext(info.is_dir, &split_extension(name)),
            score,
        });
    }
}

struct SearchFilter {
    query_lower: String,
    fuzzy_pattern: Option<Pattern>,
    exts: Vec<String>,
    min_bytes: Option<u64>,
}

impl SearchFilter {
    fn new(query: &SearchQuery) -> Self {
        let text = query.text.trim();
        Self {
            query_lower: text.to_lowercase(),
            fuzzy_pattern: (query.fuzzy && !text.is_empty()).then(|| {
                Pattern::new(
                    text,
                    CaseMatching::Ignore,
                    Normalization::Smart,
                    AtomKind::Fuzzy,
                )
            }),
            exts: query
                .ext_filter
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect(),
            min_bytes: query.min_size_kb.map(|kb| kb.saturating_mul(1024)),
        }
    }

    fn score(&self, name: &str, info: FileInfo) -> Option<u32> {
        if self
            .min_bytes
            .is_some_and(|min| info.is_dir || info.size < min)
        {
            return None;
        }
        if !self.exts.is_empty() {
            let ext = split_extension(name);
            if info.is_dir || !self.exts.contains(&ext) {
                return None;
            }
        }
        if self.query_lower.is_empty() {
            Some(100)
        } else if let Some(pattern) = &self.fuzzy_pattern {
            SEARCH_MATCHER.with(|cell| {
                let mut guard = cell.borrow_mut();
                let (ref mut matcher, ref mut buf) = *guard;
                buf.clear();
                pattern.score(Utf32Str::new(name, buf), matcher)
            })
        } else if self.query_lower.is_ascii() {
            contains_ignore_ascii_case(name, &self.query_lower).then_some(100)
        } else {
            name.to_lowercase()
                .contains(&self.query_lower)
                .then_some(100)
        }
    }
}

fn contains_ignore_ascii_case(haystack: &str, needle_lower_ascii: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower_ascii.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len())
        .any(|w| w.iter().zip(n).all(|(&a, &b)| a.to_ascii_lowercase() == b))
}

// Both paths enumerate the same entries and never descend into reparse points.
// Only ERROR_NO_MORE_FILES means normal completion after a successful FindFirst.
fn visit_directory(
    dir: &Path,
    include_hidden: bool,
    mut visit: impl FnMut(&str, FileInfo, bool) -> bool,
) -> std::io::Result<()> {
    let pattern = to_long_win_path(&dir.join("*"));
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_FILE_NOT_FOUND && dir.is_dir() {
            return Ok(());
        }
        return Err(std::io::Error::from_raw_os_error(err as i32));
    }
    let result = loop {
        let attrs = data.dwFileAttributes;
        if include_hidden || attrs & FILE_ATTRIBUTE_HIDDEN == 0 {
            let name = from_wide_null(&data.cFileName);
            if name != "." && name != ".." {
                let is_dir = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
                let info = FileInfo {
                    is_dir,
                    size: if is_dir {
                        0
                    } else {
                        ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64
                    },
                    modified: data.ftLastWriteTime,
                };
                let descend = is_dir && attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0;
                if !visit(&name, info, descend) {
                    break Ok(());
                }
            }
        }
        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            let err = unsafe { GetLastError() };
            break if err == ERROR_NO_MORE_FILES {
                Ok(())
            } else {
                Err(std::io::Error::from_raw_os_error(err as i32))
            };
        }
    };
    unsafe { FindClose(handle) };
    result
}

fn walk_dir_parallel<'s>(
    scope: &rayon::Scope<'s>,
    dir: PathBuf,
    sc: &'s SearchContext,
    unreadable: &'s AtomicUsize,
) -> std::io::Result<()> {
    if sc.stopped() {
        return Ok(());
    }
    let mut hits = Vec::new();
    let mut scanned = 0;
    let result = visit_directory(&dir, sc.include_hidden, |name, info, descend| {
        if sc.stopped() {
            return false;
        }
        if descend {
            let child = dir.join(name);
            scope.spawn(move |s| {
                if walk_dir_parallel(s, child, sc, unreadable).is_err() {
                    unreadable.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        sc.match_entry(&dir, name, info, &mut hits);
        scanned += 1;
        if scanned == 1024 {
            sc.report(scanned, std::mem::take(&mut hits));
            scanned = 0;
        }
        true
    });
    sc.report(scanned, hits);
    result
}

// Build independently of all query filters and the result cap. Keep only one
// root and its hidden-file setting, and publish only after enumeration ends.
fn build_index(sc: &SearchContext, root: PathBuf) -> std::io::Result<NameIndex> {
    let mut index = NameIndex::new(root.clone(), sc.include_hidden);
    let limits = (INDEX_LIMIT, INDEX_TEXT_MIB * 1024 * 1024);
    let mut pending = Vec::new();
    let mut dir = root;
    let mut scanned = 0;
    while !sc.stopped() {
        let parent = dir.to_string_lossy();
        let mut parent_range = None;
        let result = visit_directory(&dir, sc.include_hidden, |name, info, descend| {
            if sc.stopped() || !index.append(&parent, &mut parent_range, name, info, limits) {
                return false;
            }
            if descend {
                pending.push(index.rows.len() - 1);
            }
            scanned += 1;
            if scanned == 256 {
                sc.report(scanned, Vec::new());
                scanned = 0;
            }
            true
        });
        if let Err(error) = result {
            if dir == index.root {
                return Err(error);
            }
            index.unreadable += 1;
        }
        if index.limited {
            break;
        }
        let Some(child) = pending.pop() else { break };
        let row = &index.rows[child];
        dir = Path::new(&index.text[row.parent.clone()]).join(&index.text[row.name.clone()]);
    }
    sc.report(scanned, Vec::new());
    Ok(index)
}

fn search_index(sc: &SearchContext, index: &NameIndex) {
    let mut hits = Vec::new();
    let mut scanned = 0;
    for row in &index.rows {
        if sc.stopped() {
            break;
        }
        let parent = Path::new(&index.text[row.parent.clone()]);
        sc.match_entry(parent, &index.text[row.name.clone()], row.info, &mut hits);
        scanned += 1;
    }
    if !sc.cancel.load(Ordering::Relaxed) {
        hits.sort_unstable_by_key(|h| std::cmp::Reverse(h.score));
        sc.report(scanned, hits);
    }
}

/// Fast single-item fuzzy filter helper for in-directory type-to-filter and Ctrl+K command palette.
pub fn fuzzy_match_score(matcher: &mut Matcher, query: &str, candidate: &str) -> Option<u32> {
    if query.is_empty() {
        return Some(0);
    }
    let pat = Pattern::new(
        query,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    let mut buf = Vec::new();
    pat.score(Utf32Str::new(candidate, &mut buf), matcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::unbounded;

    fn info() -> FileInfo {
        FileInfo {
            is_dir: false,
            size: 4096,
            modified: FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
        }
    }

    #[test]
    fn index_caps_count_and_utf8_bytes_without_a_partial_row() {
        for limits in [(2, 100), (100, 8)] {
            let mut index = NameIndex::new(PathBuf::from("root"), false);
            let mut parent = None;
            assert!(index.append("root", &mut parent, "日", info(), limits));
            assert!(index.append("root", &mut parent, "x", info(), limits));
            assert!(!index.limited);
            assert!(!index.append("root", &mut parent, "y", info(), limits));
            assert!(index.limited);
            assert_eq!(index.entry_count(), 2);
            assert_eq!(index.text, "root日x");
        }
    }

    #[test]
    fn capped_search_can_still_refine_across_all_names_without_disk_access() {
        let root = PathBuf::from(r"X:\not-a-real-folder");
        let mut index = NameIndex::new(root.clone(), false);
        let mut parent = None;
        for name in ["one.pdf", "two.pdf", "測試.JPG"] {
            assert!(index.append(root.to_str().unwrap(), &mut parent, name, info(), (10, 256)));
        }
        let index = Arc::new(index);
        assert!(!index.covers(&root, true));
        assert!(!index.covers(Path::new("other"), false));
        for (text, truncated, expected) in [("", true, "one.pdf"), ("測試", false, "測試.JPG")]
        {
            let query = SearchQuery {
                root: root.clone(),
                text: text.to_string(),
                ext_filter: String::new(),
                min_size_kb: None,
                include_hidden: false,
                fuzzy: false,
                max_results: 1,
            };
            let (tx, rx) = unbounded();
            spawn_search(
                4,
                query,
                SearchSource::Snapshot(index.clone()),
                Arc::new(AtomicBool::new(false)),
                tx,
                egui::Context::default(),
            )
            .unwrap();
            let mut hits = Vec::new();
            loop {
                match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                    SearchEvent::Batch { hits: batch, .. } => hits.extend(batch),
                    SearchEvent::Finished {
                        truncated: actual, ..
                    } => {
                        assert_eq!(actual, truncated);
                        break;
                    }
                    SearchEvent::Failed { message, .. } => panic!("{message}"),
                    _ => {}
                }
            }
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].name, expected);
        }
    }
}
