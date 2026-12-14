use regex::{Regex, RegexBuilder};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseTransform {
    Keep,
    Lower,
    Upper,
    Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberingMode {
    None,
    Prefix,
    Suffix,
}

#[derive(Debug, Clone)]
pub struct BatchRenameRules {
    pub find: String,
    pub replace: String,
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub prefix: String,
    pub suffix: String,
    pub numbering: NumberingMode,
    pub number_start: u32,
    pub number_step: u32,
    pub number_padding: usize,
    pub number_separator: String,
    pub case_transform: CaseTransform,
    pub include_extension: bool,
}

impl Default for BatchRenameRules {
    fn default() -> Self {
        Self {
            find: String::new(),
            replace: String::new(),
            use_regex: false,
            case_sensitive: false,
            prefix: String::new(),
            suffix: String::new(),
            numbering: NumberingMode::None,
            number_start: 1,
            number_step: 1,
            number_padding: 3,
            number_separator: "_".to_string(),
            case_transform: CaseTransform::Keep,
            include_extension: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenamePreviewItem {
    pub original_path: PathBuf,
    pub old_name: String,
    pub new_name: String,
    pub changed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BatchRenamePlan {
    pub items: Vec<RenamePreviewItem>,
    pub regex_error: Option<String>,
    pub changed_count: usize,
    pub error_count: usize,
}

impl BatchRenamePlan {
    pub fn can_apply(&self) -> bool {
        self.regex_error.is_none() && self.error_count == 0 && self.changed_count > 0
    }
}

pub fn preview_batch_rename(
    paths: &[PathBuf],
    rules: &BatchRenameRules,
    existing_sibling_names: &[String],
) -> BatchRenamePlan {
    let compiled_regex: Result<Option<Regex>, String> = if rules.use_regex && !rules.find.is_empty()
    {
        RegexBuilder::new(&rules.find)
            .case_insensitive(!rules.case_sensitive)
            .build()
            .map(Some)
            .map_err(|e| format!("Regex 語法錯誤: {}", e))
    } else {
        Ok(None)
    };

    let regex_error = compiled_regex.as_ref().err().cloned();
    let regex_opt = compiled_regex.ok().flatten();

    let source_names_lower: HashSet<String> = paths
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
        .map(|s| s.to_lowercase())
        .collect();

    let untouched_siblings_lower: HashSet<String> = existing_sibling_names
        .iter()
        .map(|s| s.to_lowercase())
        .filter(|s| !source_names_lower.contains(s))
        .collect();

    let mut items = Vec::with_capacity(paths.len());
    let mut target_counts: HashMap<String, usize> = HashMap::new();

    for (idx, path) in paths.iter().enumerate() {
        let old_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let is_dir = path.is_dir();

        let (stem, ext_with_dot) = if rules.include_extension || is_dir {
            (old_name.clone(), String::new())
        } else {
            split_stem_and_ext(&old_name)
        };

        let mut work = stem;

        // 1. Find & replace
        if !rules.find.is_empty() {
            if let Some(ref re) = regex_opt {
                work = re.replace_all(&work, rules.replace.as_str()).into_owned();
            } else if !rules.use_regex {
                work = replace_plain(&work, &rules.find, &rules.replace, rules.case_sensitive);
            }
        }

        // 2. Prefix & suffix
        if !rules.prefix.is_empty() || !rules.suffix.is_empty() {
            work = format!("{}{}{}", rules.prefix, work, rules.suffix);
        }

        // 3. Numbering
        let num_val = rules
            .number_start
            .saturating_add((idx as u32).saturating_mul(rules.number_step.max(1)));
        let num_str = format!("{:0width$}", num_val, width = rules.number_padding.clamp(1, 8));
        match rules.numbering {
            NumberingMode::None => {}
            NumberingMode::Prefix => {
                work = format!("{}{}{}", num_str, rules.number_separator, work);
            }
            NumberingMode::Suffix => {
                work = format!("{}{}{}", work, rules.number_separator, num_str);
            }
        }

        // Also expand explicit {n} placeholder if typed in prefix/suffix/replace
        if work.contains("{n}") {
            work = work.replace("{n}", &num_str);
        }

        // 4. Case transform
        work = apply_case(&work, rules.case_transform);

        let new_name = format!("{}{}", work, ext_with_dot);
        let changed = new_name != old_name;
        let lower = new_name.to_lowercase();
        *target_counts.entry(lower).or_insert(0) += 1;

        items.push(RenamePreviewItem {
            original_path: path.clone(),
            old_name,
            new_name,
            changed,
            error: None,
        });
    }

    // Validation pass
    let mut changed_count = 0;
    let mut error_count = 0;
    for item in &mut items {
        if let Some(err) = validate_windows_filename(&item.new_name) {
            item.error = Some(err);
        } else {
            let lower = item.new_name.to_lowercase();
            if target_counts.get(&lower).copied().unwrap_or(0) > 1 {
                item.error = Some("目標檔名與其他待改名項目重複".to_string());
            } else if item.changed && untouched_siblings_lower.contains(&lower) {
                item.error = Some("與目錄中現有檔案名稱衝突".to_string());
            }
        }

        if item.changed {
            changed_count += 1;
        }
        if item.error.is_some() {
            error_count += 1;
        }
    }

    BatchRenamePlan {
        items,
        regex_error,
        changed_count,
        error_count,
    }
}

/// Executes a validated batch rename plan safely using a two-phase temporary rename
/// so swap cycles (e.g. `a.txt -> b.txt`, `b.txt -> a.txt`) and case-only renames never collide.
pub fn execute_batch_rename(plan: &BatchRenamePlan) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if !plan.can_apply() {
        return Err("重新命名計畫包含錯誤或沒有變更".to_string());
    }

    let to_rename: Vec<&RenamePreviewItem> = plan.items.iter().filter(|i| i.changed).collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    // Phase 1: Rename all changed entries to unique temporary names
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(to_rename.len());
    for (idx, item) in to_rename.iter().enumerate() {
        let parent = item
            .original_path
            .parent()
            .unwrap_or_else(|| Path::new(""));
        let tmp_path = parent.join(format!(".velo_tmp_ren_{}_{}", stamp, idx));
        let final_path = parent.join(&item.new_name);

        if let Err(e) = fs::rename(&item.original_path, &tmp_path) {
            // Rollback phase 1
            for (orig, tmp, _) in staged.into_iter().rev() {
                let _ = fs::rename(&tmp, &orig);
            }
            return Err(format!("重新命名「{}」失敗: {}", item.old_name, e));
        }
        staged.push((item.original_path.clone(), tmp_path, final_path));
    }

    // Phase 2: Move temp names to their final target names
    let mut finalized: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(staged.len());
    for (orig, tmp, final_path) in &staged {
        if let Err(e) = fs::rename(tmp, final_path) {
            // Best-effort rollback
            for (f_orig, f_final) in finalized.into_iter().rev() {
                let _ = fs::rename(&f_final, &f_orig);
            }
            for (s_orig, s_tmp, _) in &staged {
                if s_tmp.exists() {
                    let _ = fs::rename(s_tmp, s_orig);
                }
            }
            return Err(format!("寫入新檔名失敗 ({}): {}", orig.display(), e));
        }
        finalized.push((orig.clone(), final_path.clone()));
    }

    Ok(finalized)
}

fn split_stem_and_ext(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < name.len() => {
            (name[..idx].to_string(), name[idx..].to_string())
        }
        _ => (name.to_string(), String::new()),
    }
}

fn replace_plain(input: &str, find: &str, replace: &str, case_sensitive: bool) -> String {
    if find.is_empty() {
        return input.to_string();
    }
    if case_sensitive {
        return input.replace(find, replace);
    }
    // Unicode-safe case-insensitive replacement using regex::escape
    if let Ok(re) = RegexBuilder::new(&regex::escape(find))
        .case_insensitive(true)
        .build()
    {
        re.replace_all(input, regex::NoExpand(replace)).into_owned()
    } else {
        input.to_string()
    }
}

fn apply_case(s: &str, mode: CaseTransform) -> String {
    match mode {
        CaseTransform::Keep => s.to_string(),
        CaseTransform::Lower => s.to_lowercase(),
        CaseTransform::Upper => s.to_uppercase(),
        CaseTransform::Title => {
            let mut out = String::with_capacity(s.len());
            let mut cap_next = true;
            for ch in s.chars() {
                if ch.is_whitespace() || ch == '_' || ch == '-' || ch == '.' {
                    out.push(ch);
                    cap_next = true;
                } else if cap_next {
                    for uc in ch.to_uppercase() {
                        out.push(uc);
                    }
                    cap_next = false;
                } else {
                    for lc in ch.to_lowercase() {
                        out.push(lc);
                    }
                }
            }
            out
        }
    }
}

pub fn validate_windows_filename(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return Some("檔名不能為空".to_string());
    }
    if name == "." || name == ".." {
        return Some("不允許使用保留名稱".to_string());
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Some("Windows 檔名不能以空白或句點結尾".to_string());
    }
    for ch in name.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (ch as u32) < 32 {
            return Some(format!("包含 Windows 禁止字元 '{}'", ch));
        }
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Some(format!("'{}' 為 Windows 系統保留名稱", stem));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_preview_regex_and_numbering() {
        let paths = vec![
            PathBuf::from(r"C:\tmp\IMG_001.jpg"),
            PathBuf::from(r"C:\tmp\IMG_002.jpg"),
        ];
        let mut rules = BatchRenameRules::default();
        rules.find = r"IMG_\d+".to_string();
        rules.replace = "trip".to_string();
        rules.use_regex = true;
        rules.numbering = NumberingMode::Suffix;
        rules.number_start = 10;
        rules.number_padding = 2;

        let plan = preview_batch_rename(&paths, &rules, &[]);
        assert!(plan.can_apply());
        assert_eq!(plan.items[0].new_name, "trip_10.jpg");
        assert_eq!(plan.items[1].new_name, "trip_11.jpg");
    }

    #[test]
    fn test_detects_collision_and_invalid_chars() {
        let paths = vec![PathBuf::from(r"C:\tmp\a.txt"), PathBuf::from(r"C:\tmp\b.txt")];
        let mut rules = BatchRenameRules::default();
        rules.find = "a".to_string();
        rules.replace = "b".to_string();
        let plan = preview_batch_rename(&paths, &rules, &["a.txt".into(), "b.txt".into()]);
        assert!(!plan.can_apply());
        assert!(plan.error_count >= 1);

        assert!(validate_windows_filename("CON.txt").is_some());
        assert!(validate_windows_filename("bad:name.txt").is_some());
        assert!(validate_windows_filename("ok_檔名.txt").is_none());
    }

    #[test]
    fn test_execute_cycle_swap_safely() {
        let dir = std::env::temp_dir().join("swiftdir_test_batch_swap");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p1 = dir.join("1.txt");
        let p2 = dir.join("2.txt");
        fs::write(&p1, b"first").unwrap();
        fs::write(&p2, b"second").unwrap();

        // Rename 1.txt -> 2.txt and 2.txt -> 3.txt (classic overlapping chain)
        let mut rules = BatchRenameRules::default();
        rules.find = r"\d+".to_string();
        rules.replace = "".to_string();
        rules.use_regex = true;
        rules.numbering = NumberingMode::Prefix;
        rules.number_start = 2;
        rules.number_padding = 1;
        rules.number_separator = "".to_string();

        let plan = preview_batch_rename(
            &[p1.clone(), p2.clone()],
            &rules,
            &["1.txt".into(), "2.txt".into()],
        );
        assert!(plan.can_apply(), "plan errors: {:?}", plan.items);
        let pairs = execute_batch_rename(&plan).unwrap();
        assert_eq!(pairs.len(), 2);
        assert_eq!(fs::read_to_string(dir.join("2.txt")).unwrap(), "first");
        assert_eq!(fs::read_to_string(dir.join("3.txt")).unwrap(), "second");

        let _ = fs::remove_dir_all(&dir);
    }
}
