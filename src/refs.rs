use std::collections::{HashSet, VecDeque};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::util::{
    clean_path_string, decode_text, encode_ps_script, encode_text, path_to_string,
    replace_path_in_text,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SCAN_SCRIPT: &str = include_str!("../scripts/scan_refs.ps1");
const APPLY_SCRIPT: &str = include_str!("../scripts/apply_refs.ps1");

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RefMeta {
    #[serde(rename = "type", default)]
    pub rtype: String,
    #[serde(default)]
    pub hive: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value_name: String,
    #[serde(default)]
    pub value_kind: String,
    #[serde(default)]
    pub old_data: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RefItem {
    pub kind: String,
    pub source: String,
    pub snippet: String,
    pub auto: bool,
    #[serde(default)]
    pub meta: RefMeta,
}

#[derive(Deserialize)]
struct ScanOutput {
    #[serde(default)]
    items: Vec<RefItem>,
}

pub fn scan_references(folder: &str) -> Vec<RefItem> {
    let folder = clean_path_string(folder);
    let mut items: Vec<RefItem> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1) PowerShell (registry, env, shortcuts, tasks) and 2) text config files
    // run in parallel so the UI waits for the slower of the two, not their sum.
    let (ps_items, cfg_items) = std::thread::scope(|scope| {
        let folder_ref = folder.as_str();
        let handle = scope.spawn(move || run_scan_script(folder_ref).unwrap_or_default());
        let cfg = scan_config_files(&folder);
        let ps = handle.join().unwrap_or_default();
        (ps, cfg)
    });
    for it in ps_items {
        let key = format!("{}|{}|{}", it.kind, it.source, it.snippet);
        if seen.insert(key) {
            items.push(it);
        }
    }
    for it in cfg_items {
        let key = format!("{}|{}", it.kind, it.source);
        if seen.insert(key) {
            items.push(it);
        }
    }
    // Sort: auto-modifiable first, then kind
    items.sort_by(|a, b| {
        b.auto
            .cmp(&a.auto)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.source.to_lowercase().cmp(&b.source.to_lowercase()))
    });
    items
}

fn run_scan_script(folder: &str) -> Result<Vec<RefItem>, String> {
    let script_path = encode_ps_script(SCAN_SCRIPT);
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path,
            "-Path",
            folder,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&script_path);
    let output = output.map_err(|e| format!("启动 PowerShell 扫描失败: {}", e))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text.find('{').ok_or_else(|| {
        format!(
            "扫描脚本没有返回 JSON: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })?;
    let end = text.rfind('}').unwrap_or(text.len().saturating_sub(1));
    let json = &text[start..=end.min(text.len().saturating_sub(1))];
    let parsed: ScanOutput =
        serde_json::from_str(json).map_err(|e| format!("解析扫描结果失败: {}", e))?;
    Ok(parsed.items)
}

fn config_roots() -> Vec<(PathBuf, usize)> {
    config_roots_from(&|key| std::env::var(key).ok())
}

fn config_roots_from(get: &dyn Fn(&str) -> Option<String>) -> Vec<(PathBuf, usize)> {
    let mut roots = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut add = |p: PathBuf, depth: usize, require_exists: bool| {
        if require_exists && !p.exists() {
            return;
        }
        let key = p
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase();
        if seen.insert(key) {
            roots.push((p, depth));
        }
    };
    // Public documents hold shared app data/path configs, e.g. Tencent\QQ\UserDataInfo.ini
    // stores QQ's custom "Tencent Files" location. Scan this small root first so huge
    // per-user app-data trees can never use up the budget before reaching it.
    if let Some(v) = get("PUBLIC") {
        add(PathBuf::from(&v).join("Documents"), 4, true);
    }
    if let Some(v) = get("APPDATA") {
        add(PathBuf::from(v), 6, false);
    }
    if let Some(v) = get("PROGRAMDATA") {
        add(PathBuf::from(v), 4, false);
    }
    if let Some(v) = get("LOCALAPPDATA") {
        add(PathBuf::from(v), 5, false);
    }
    if let Some(home) = get("USERPROFILE") {
        add(PathBuf::from(&home).join(".config"), 5, true);
        add(PathBuf::from(&home).join("Documents"), 4, true);
    }
    for key in ["OneDrive", "OneDriveCommercial"] {
        if let Some(v) = get(key) {
            add(PathBuf::from(v).join("Documents"), 4, true);
        }
    }
    roots
}

fn skip_dir_name(name: &str) -> bool {
    let n = name.to_lowercase();
    matches!(
        n.as_str(),
        "cache"
            | "caches"
            | "code cache"
            | "gpucache"
            | "dawncache"
            | "dawngraphitecache"
            | "dawnwebgpucache"
            | "shadercache"
            | "temp"
            | "tmp"
            | "crashdumps"
            | "logs"
            | "log"
            | "node_modules"
            | ".git"
            | "packages"
            | "webcache"
            | "service worker"
            | "indexeddb"
            | "processed"
            | "backup"
            | "backups"
            | "foldermigrationassistant"
            | "d3dscache"
            | "nvidia"
            | "nvidia corporation"
            | "packages cache"
    )
}

fn allowed_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "json"
            | "ini"
            | "cfg"
            | "conf"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "properties"
            | "txt"
            | "env"
            | "config"
            | "settings"
            | "rc"
            | "editorconfig"
            | "local"
            | "user"
    ) || path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with('.'))
        .unwrap_or(false)
}

fn is_writable_file(path: &Path) -> bool {
    fs::OpenOptions::new().write(true).open(path).is_ok()
}

fn scan_config_files(folder: &str) -> Vec<RefItem> {
    const MAX_FILES_PER_ROOT: usize = 3000;
    const MAX_DIRS_PER_ROOT: usize = 2000;
    scan_config_files_from(
        &config_roots(),
        folder,
        MAX_FILES_PER_ROOT,
        MAX_DIRS_PER_ROOT,
    )
}

fn scan_config_files_from(
    roots: &[(PathBuf, usize)],
    folder: &str,
    max_files_per_root: usize,
    max_dirs_per_root: usize,
) -> Vec<RefItem> {
    let mut out = Vec::new();
    const MAX_FILE_BYTES: u64 = 256 * 1024;
    const MAX_RESULTS: usize = 60;
    for (root, max_depth) in roots {
        if out.len() >= MAX_RESULTS {
            break;
        }
        if !root.exists() {
            continue;
        }
        // Every root gets its own budget. A huge LOCALAPPDATA/LOCALAPPDATA tree must not
        // starve Public Documents, ProgramData or .config.
        let mut files_scanned = 0usize;
        let mut dirs_scanned = 0usize;
        let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
        queue.push_back((root.clone(), 0usize));
        while let Some((dir, depth)) = queue.pop_front() {
            if files_scanned >= max_files_per_root || out.len() >= MAX_RESULTS {
                break;
            }
            if depth > *max_depth {
                continue;
            }
            if dirs_scanned >= max_dirs_per_root {
                break;
            }
            dirs_scanned += 1;
            let rd = match fs::read_dir(&dir) {
                Ok(r) => r,
                Err(_) => continue,
            };
            for entry in rd.flatten() {
                if files_scanned >= max_files_per_root || out.len() >= MAX_RESULTS {
                    break;
                }
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                let ft = match entry.file_type() {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    if skip_dir_name(&name) || name.starts_with('.') {
                        continue;
                    }
                    if depth < *max_depth {
                        queue.push_back((p, depth + 1));
                    }
                    continue;
                }
                if !ft.is_file() || !allowed_ext(&p) {
                    continue;
                }
                let md = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if md.len() == 0 || md.len() > MAX_FILE_BYTES {
                    continue;
                }
                files_scanned += 1;
                let bytes = match fs::read(&p) {
                    Ok(b) => b,
                    Err(_) => continue,
                };
                let text = match decode_text(&bytes) {
                    Some((_, t)) => t,
                    None => continue,
                };
                if let Some(snippet) = snippet_if_contains(&text, folder) {
                    out.push(RefItem {
                        kind: "配置文件".into(),
                        source: path_to_string(&p),
                        snippet,
                        auto: is_writable_file(&p),
                        meta: RefMeta {
                            rtype: "file".into(),
                            path: path_to_string(&p),
                            ..Default::default()
                        },
                    });
                }
            }
        }
    }
    out
}

pub fn snippet_if_contains(text: &str, folder: &str) -> Option<String> {
    let folder = clean_path_string(folder);
    let (pos, match_end) = crate::util::first_path_match(text, &folder)?;
    let mut start = pos.saturating_sub(70);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (match_end + 150).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    let mut snippet = text[start..end].replace(['\r', '\n', '\t'], " ");
    snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
    if snippet.len() > 330 {
        snippet.truncate(330);
        while !snippet.is_char_boundary(snippet.len()) {
            snippet.pop();
        }
        snippet.push('…');
    }
    Some(snippet)
}

#[derive(Deserialize)]
struct ApplyResult {
    ok: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    done: Vec<String>,
}

pub fn apply_actions(
    old_path: &str,
    new_path: &str,
    actions: &[serde_json::Value],
) -> Result<Vec<String>, String> {
    let payload = serde_json::json!({
        "old": clean_path_string(old_path),
        "new": clean_path_string(new_path),
        "actions": actions,
    });
    let tmp_json = std::env::temp_dir().join(format!(
        "fma_apply_{}.json",
        chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    fs::write(
        &tmp_json,
        serde_json::to_vec(&payload).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("写临时文件失败: {}", e))?;
    let script_path = encode_ps_script(APPLY_SCRIPT);
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path,
            "-InputJson",
            &path_to_string(&tmp_json),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&tmp_json);
    let _ = fs::remove_file(&script_path);
    let output = output.map_err(|e| format!("启动 PowerShell 修改引用失败: {}", e))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text.find('{').ok_or_else(|| {
        format!(
            "修改脚本无输出: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })?;
    let end = text.rfind('}').unwrap_or(text.len().saturating_sub(1));
    let parsed: ApplyResult =
        serde_json::from_str(&text[start..=end.min(text.len().saturating_sub(1))])
            .map_err(|e| format!("解析修改结果失败: {}", e))?;
    if parsed.ok {
        Ok(parsed.done)
    } else {
        Err(format!("修改引用失败: {}", parsed.message))
    }
}

pub fn choose_folder_dialog(title: &str) -> Option<String> {
    let script = r#"param([string]$Title)
Add-Type -AssemblyName System.Windows.Forms
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$d = New-Object System.Windows.Forms.FolderBrowserDialog
$d.Description = $Title
$d.ShowNewFolderButton = $true
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  [Console]::Out.Write($d.SelectedPath)
}"#;
    let script_path = encode_ps_script(script);
    let output = Command::new("powershell.exe")
        .args([
            "-Sta",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path,
            "-Title",
            title,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&script_path);
    let output = output.ok()?;
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(clean_path_string(&s))
    }
}

pub fn modify_config_file(path: &str, old_path: &str, new_path: &str) -> Result<usize, String> {
    let p = Path::new(path);
    let bytes = fs::read(p).map_err(|e| format!("读取配置文件失败 {}: {}", path, e))?;
    let (encoding, text) = match decode_text(&bytes) {
        Some(v) => v,
        None => return Err(format!("不是可修改的文本配置: {}", path)),
    };
    let (new_text, count) = replace_path_in_text(&text, old_path, new_path);
    if count == 0 {
        return Ok(0);
    }
    let encoded = encode_text(encoding, &new_text).ok_or_else(|| {
        let label = match encoding {
            crate::util::TextEncoding::Gbk => "GBK/ANSI",
            crate::util::TextEncoding::Utf16Le => "UTF-16 LE",
            crate::util::TextEncoding::Utf16Be => "UTF-16 BE",
            crate::util::TextEncoding::Utf8 => "UTF-8",
        };
        format!(
            "配置文件含有 {} 编码无法表示的字符，为避免写坏已放弃修改: {}",
            label, path
        )
    })?;
    fs::write(p, encoded).map_err(|e| format!("写入配置文件失败 {}: {}", path, e))?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_snippet_requires_full_path_boundary() {
        let old = r"C:\Apps\Demo";
        assert!(snippet_if_contains(r"dir=C:\Apps\Demo\data", old).is_some());
        assert!(snippet_if_contains(r#"{"dir":"C:\\Apps\\Demo\\data"}"#, old).is_some());
        assert!(snippet_if_contains("dir=C:/Apps/Demo/data", old).is_some());
        assert!(snippet_if_contains(r"dir=C:\Apps\Demo2\data", old).is_none());
        assert!(snippet_if_contains(r"dir=C:\Apps\Demo_old\data", old).is_none());
        assert!(snippet_if_contains(r"dir=C:\Other\C:\Apps\Demo2", old).is_none());
    }

    #[test]
    fn readonly_config_is_not_marked_writable() {
        let p = std::env::temp_dir().join(format!("fma_writable_test_{}.ini", std::process::id()));
        fs::write(&p, "dir=C:\\Demo").unwrap();
        assert!(is_writable_file(&p));
        let mut perm = fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&p, perm).unwrap();
        assert!(!is_writable_file(&p));
        let mut perm = fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(false);
        fs::set_permissions(&p, perm).unwrap();
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn utf16_config_is_detected_and_modified_without_losing_encoding() {
        let dir = std::env::temp_dir().join(format!("fma_utf16_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = r"C:\Demo\OldFolder";
        let new = r"D:\Moved\OldFolder";
        let p = dir.join("settings.ini");
        let original = format!("[Paths]\r\nDataDir={}\\data\r\n", old);
        fs::write(&p, encode_text(crate::util::TextEncoding::Utf16Le, &original).unwrap()).unwrap();
        let bytes = fs::read(&p).unwrap();
        let (enc, text) = decode_text(&bytes).unwrap();
        assert_eq!(enc, crate::util::TextEncoding::Utf16Le);
        assert!(snippet_if_contains(&text, old).is_some());
        let count = modify_config_file(&path_to_string(&p), old, new).unwrap();
        assert_eq!(count, 1);
        let written = fs::read(&p).unwrap();
        assert_eq!(&written[..2], &[0xFF, 0xFE]);
        let (enc, text) = decode_text(&written).unwrap();
        assert_eq!(enc, crate::util::TextEncoding::Utf16Le);
        assert_eq!(text, format!("[Paths]\r\nDataDir={}\\data\r\n", new));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_scan_budget_is_per_root_so_later_roots_are_not_starved() {
        let dir = std::env::temp_dir().join(format!("fma_roots_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let first = dir.join("first");
        let second = dir.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(first.join("a.ini"), r"dir=C:\Demo\one").unwrap();
        fs::write(first.join("b.ini"), r"dir=C:\Demo\two").unwrap();
        fs::write(second.join("found.ini"), r"dir=C:\Demo\three").unwrap();
        let roots = vec![(first.clone(), 3usize), (second.clone(), 3usize)];
        let items = scan_config_files_from(&roots, r"C:\Demo", 1, 100);
        assert!(
            items.iter().any(|r| r.source.contains("second")),
            "later root was starved by first root budget: {:?}",
            items
        );
        assert!(
            items.iter().filter(|r| r.source.contains("first")).count() == 1,
            "first root should stop at its own budget: {:?}",
            items
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_roots_include_user_and_onedrive_documents_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("fma_docs_roots_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let public_docs = dir.join("public").join("Documents");
        let appdata = dir.join("appdata");
        let programdata = dir.join("programdata");
        let local = dir.join("local");
        let profile = dir.join("profile");
        let profile_config = profile.join(".config");
        let profile_docs = profile.join("Documents");
        let onedrive = dir.join("onedrive");
        let onedrive_docs = onedrive.join("Documents");
        for p in [
            &public_docs,
            &appdata,
            &programdata,
            &local,
            &profile_config,
            &profile_docs,
            &onedrive_docs,
        ] {
            fs::create_dir_all(p).unwrap();
        }
        let roots = config_roots_from(&|key| match key {
            "PUBLIC" => Some(path_to_string(&dir.join("public"))),
            "APPDATA" => Some(path_to_string(&appdata)),
            "PROGRAMDATA" => Some(path_to_string(&programdata)),
            "LOCALAPPDATA" => Some(path_to_string(&local)),
            "USERPROFILE" => Some(path_to_string(&profile)),
            "OneDrive" => Some(path_to_string(&onedrive)),
            _ => None,
        });
        assert!(
            roots.iter().any(|(p, d)| p == &profile_docs && *d == 4),
            "user Documents root not included: {:?}",
            roots
        );
        assert!(
            roots.iter().any(|(p, d)| p == &onedrive_docs && *d == 4),
            "OneDrive Documents root not included: {:?}",
            roots
        );
        assert_eq!(roots.len(), 7, "unexpected duplicate or missing root: {:?}", roots);

        let deduped = config_roots_from(&|key| match key {
            "USERPROFILE" => Some(path_to_string(&profile)),
            "OneDrive" => Some(path_to_string(&profile)),
            "OneDriveCommercial" => Some(path_to_string(&profile)),
            _ => None,
        });
        assert_eq!(
            deduped.iter().filter(|(p, _)| p == &profile_docs).count(),
            1,
            "Documents root must not be scanned twice: {:?}",
            deduped
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "checks this PC's real user Documents root is included (read-only)"]
    fn real_user_documents_root_is_included() {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let docs = PathBuf::from(&home).join("Documents");
        if !docs.is_dir() {
            println!("skip: user Documents folder not present on this PC");
            return;
        }
        let roots = config_roots();
        let docs_s = path_to_string(&docs);
        assert!(
            roots
                .iter()
                .any(|(p, d)| *d == 4 && p.to_string_lossy().eq_ignore_ascii_case(&docs_s)),
            "user Documents root was not included: {:?}",
            roots
        );
        // A full config scan with an impossible path should finish cleanly while
        // walking every configured root, including the real Documents folder.
        let refs = scan_config_files(r"Z:\__fma_never_matching_path__\Nonexistent");
        assert!(refs.is_empty(), "unexpected reference matches: {:?}", refs);
    }

    #[test]
    #[ignore = "checks this PC's real Public Documents path config (QQ)"]
    fn real_public_documents_config_is_scanned() {
        let public = std::env::var("PUBLIC").unwrap_or_default();
        let qq_cfg = PathBuf::from(&public)
            .join("Documents")
            .join("Tencent")
            .join("QQ")
            .join("UserDataInfo.ini");
        let qq_data = PathBuf::from(r"D:\Software\QQ_Documents\Tencent Files");
        if !qq_cfg.is_file() || !qq_data.is_dir() {
            println!("skip: QQ config/data path not present on this PC");
            return;
        }
        let refs = scan_config_files(&path_to_string(&qq_data));
        assert!(
            refs.iter()
                .any(|r| r.source.eq_ignore_ascii_case(&path_to_string(&qq_cfg))),
            "Public Documents config was not scanned: {:?}",
            refs
        );
    }

    #[test]
    fn gbk_config_is_detected_and_modified_without_losing_encoding() {
        let dir = std::env::temp_dir().join(format!("fma_gbk_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = r"C:\Demo\资料";
        let new = r"D:\Moved\资料";
        let p = dir.join("legacy.ini");
        let original = format!("[路径]\r\n数据目录={}\\数据\r\n", old);
        let enc = crate::util::TextEncoding::Gbk;
        fs::write(&p, encode_text(enc, &original).unwrap()).unwrap();
        let bytes = fs::read(&p).unwrap();
        let (detected, text) = decode_text(&bytes).unwrap();
        assert_eq!(detected, enc);
        assert!(snippet_if_contains(&text, old).is_some());
        let count = modify_config_file(&path_to_string(&p), old, new).unwrap();
        assert_eq!(count, 1);
        let written = fs::read(&p).unwrap();
        let (detected, text) = decode_text(&written).unwrap();
        assert_eq!(detected, enc);
        assert_eq!(text, format!("[路径]\r\n数据目录={}\\数据\r\n", new));

        let before = fs::read(&p).unwrap();
        let err = modify_config_file(&path_to_string(&p), new, r"E:\移动\😀").unwrap_err();
        assert!(err.contains("无法表示"), "unexpected error: {}", err);
        assert_eq!(fs::read(&p).unwrap(), before, "failed encode must not touch file");
        let _ = fs::remove_dir_all(&dir);
    }
}
