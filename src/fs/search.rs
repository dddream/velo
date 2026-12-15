use crate::model::{split_extension, FileKind};
use crate::win::{filetime_to_local_string, from_wide_null, to_long_win_path};
use crossbeam_channel::Sender;
use eframe::egui;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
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

#[derive(Debug)]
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
    Finished {
        search_id: u64,
        scanned: u64,
        elapsed_ms: f64,
        truncated: bool,
    },
}

pub fn spawn_search(
    search_id: u64,
    query: SearchQuery,
    cancel: Arc<AtomicBool>,
    tx: Sender<SearchEvent>,
    ctx: egui::Context,
) {
    let _ = std::thread::Builder::new()
        .name("velo-search".to_string())
        .spawn(move || {
            let start = Instant::now();
            let scanned = Arc::new(AtomicU64::new(0));
            let found_count = Arc::new(AtomicU64::new(0));
            let truncated = Arc::new(AtomicBool::new(false));
            let last_progress = Arc::new(Mutex::new(Instant::now()));

            let exts: Vec<String> = query
                .ext_filter
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();

            let query_trimmed = query.text.trim().to_string();
            let query_lower = query_trimmed.to_lowercase();
            let fuzzy_pattern = if query.fuzzy && !query_trimmed.is_empty() {
                Some(Pattern::new(
                    &query_trimmed,
                    CaseMatching::Ignore,
                    Normalization::Smart,
                    AtomKind::Fuzzy,
                ))
            } else {
                None
            };
            let min_bytes = query.min_size_kb.map(|kb| kb.saturating_mul(1024));
            let max_results = query.max_results.max(100);

            let shared = Arc::new(SearchContext {
                search_id,
                query_text: query_trimmed,
                query_lower,
                fuzzy_pattern,
                exts,
                min_bytes,
                include_hidden: query.include_hidden,
                max_results: max_results as u64,
                cancel: Arc::clone(&cancel),
                scanned: Arc::clone(&scanned),
                found_count: Arc::clone(&found_count),
                truncated: Arc::clone(&truncated),
                last_progress,
                tx: tx.clone(),
                ctx: ctx.clone(),
            });

            rayon::scope(|s| {
                walk_dir_parallel(s, query.root, shared);
            });

            if !cancel.load(Ordering::Relaxed) {
                let _ = tx.send(SearchEvent::Finished {
                    search_id,
                    scanned: scanned.load(Ordering::Relaxed),
                    elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
                    truncated: truncated.load(Ordering::Relaxed),
                });
                ctx.request_repaint();
            }
        });
}

struct SearchContext {
    search_id: u64,
    query_text: String,
    query_lower: String,
    fuzzy_pattern: Option<Pattern>,
    exts: Vec<String>,
    min_bytes: Option<u64>,
    include_hidden: bool,
    max_results: u64,
    cancel: Arc<AtomicBool>,
    scanned: Arc<AtomicU64>,
    found_count: Arc<AtomicU64>,
    truncated: Arc<AtomicBool>,
    last_progress: Arc<Mutex<Instant>>,
    tx: Sender<SearchEvent>,
    ctx: egui::Context,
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

fn walk_dir_parallel<'scope>(
    scope: &rayon::Scope<'scope>,
    mut dir: PathBuf,
    sc: Arc<SearchContext>,
) {
    let query_is_ascii = sc.query_lower.is_ascii();

    loop {
        if sc.cancel.load(Ordering::Relaxed) || sc.truncated.load(Ordering::Relaxed) {
            return;
        }

        let pattern_w = to_long_win_path(&dir.join("*"));
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let handle = unsafe {
            FindFirstFileExW(
                pattern_w.as_ptr(),
                FindExInfoBasic,
                &mut data as *mut WIN32_FIND_DATAW as *mut _,
                FindExSearchNameMatch,
                null_mut(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return;
        }

        let mut parent_display: Option<String> = None;
        let mut local_hits = Vec::new();
        let mut subdirs = Vec::new();
        let mut local_scanned = 0u64;

        loop {
            if local_scanned & 0xFF == 0
                && (sc.cancel.load(Ordering::Relaxed) || sc.truncated.load(Ordering::Relaxed))
            {
                break;
            }

            let name = from_wide_null(&data.cFileName);
            if name != "." && name != ".." {
                local_scanned += 1;
                let attrs = data.dwFileAttributes;
                let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN) != 0;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;

                if sc.include_hidden || !is_hidden {
                    if is_dir && !is_reparse {
                        subdirs.push(dir.join(&name));
                    }

                    let size = if is_dir {
                        0
                    } else {
                        ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64)
                    };

                    let size_ok = match sc.min_bytes {
                        Some(min_b) => !is_dir && size >= min_b,
                        None => true,
                    };

                    if size_ok {
                        let ext_opt = if !is_dir && !sc.exts.is_empty() {
                            Some(split_extension(&name))
                        } else {
                            None
                        };
                        let ext_ok = sc.exts.is_empty()
                            || (!is_dir
                                && ext_opt
                                    .as_deref()
                                    .is_some_and(|ex| sc.exts.iter().any(|e| e == ex)));

                        if ext_ok {
                            let match_score = if sc.query_text.is_empty() {
                                Some(100)
                            } else if let Some(ref pat) = sc.fuzzy_pattern {
                                SEARCH_MATCHER.with(|cell| {
                                    let mut guard = cell.borrow_mut();
                                    let (ref mut m, ref mut buf) = *guard;
                                    buf.clear();
                                    pat.score(Utf32Str::new(&name, buf), m)
                                })
                            } else if query_is_ascii {
                                contains_ignore_ascii_case(&name, &sc.query_lower).then_some(100)
                            } else if name.to_lowercase().contains(&sc.query_lower) {
                                Some(100)
                            } else {
                                None
                            };

                            if let Some(score) = match_score {
                                let prev = sc.found_count.fetch_add(1, Ordering::Relaxed);
                                if prev >= sc.max_results {
                                    sc.truncated.store(true, Ordering::Relaxed);
                                    break;
                                }
                                let ext_lower = if is_dir {
                                    String::new()
                                } else {
                                    ext_opt.unwrap_or_else(|| split_extension(&name))
                                };
                                let (_, modified_str) =
                                    filetime_to_local_string(data.ftLastWriteTime);
                                let kind = FileKind::from_ext(is_dir, &ext_lower);
                                let full_path = dir.join(&name);
                                let pdisp = parent_display
                                    .get_or_insert_with(|| dir.to_string_lossy().into_owned())
                                    .clone();
                                local_hits.push(SearchHit {
                                    name,
                                    path: full_path,
                                    parent_display: pdisp,
                                    is_dir,
                                    size,
                                    modified_str,
                                    kind,
                                    score,
                                });
                            }
                        }
                    }
                }
            }

            if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                break;
            }
        }

        unsafe { FindClose(handle) };

        let total_scanned = sc.scanned.fetch_add(local_scanned, Ordering::Relaxed) + local_scanned;
        if !local_hits.is_empty() {
            let _ = sc.tx.send(SearchEvent::Batch {
                search_id: sc.search_id,
                hits: local_hits,
                scanned: total_scanned,
            });
            sc.ctx.request_repaint();
        } else if let Ok(mut last) = sc.last_progress.try_lock() {
            if last.elapsed() >= Duration::from_millis(90) {
                *last = Instant::now();
                let _ = sc.tx.send(SearchEvent::Progress {
                    search_id: sc.search_id,
                    scanned: total_scanned,
                });
                sc.ctx.request_repaint();
            }
        }

        if sc.cancel.load(Ordering::Relaxed) || sc.truncated.load(Ordering::Relaxed) {
            return;
        }

        // Fan out subdirectories onto rayon's work-stealing pool
        if subdirs.len() == 1 {
            if let Some(only) = subdirs.pop() {
                dir = only;
                continue;
            }
            return;
        } else {
            for sub in subdirs {
                let sc_clone = Arc::clone(&sc);
                scope.spawn(move |s| {
                    walk_dir_parallel(s, sub, sc_clone);
                });
            }
            return;
        }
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
