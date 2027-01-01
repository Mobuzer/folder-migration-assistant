use std::fs;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;

use crate::util::{clean_path_string, encode_ps_script, is_under, path_to_string, same_path};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SOFTWARE_SCRIPT: &str = include_str!("../scripts/scan_software.ps1");

#[derive(Clone, Debug, Deserialize, Default)]
pub struct SoftwareInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub installed: bool,
}

#[derive(Deserialize)]
struct ScanOutput {
    #[serde(default)]
    items: Vec<SoftwareInfo>,
}

#[derive(Clone, Debug)]
pub struct SoftwareUse {
    pub name: String,
    pub meta: String,
    pub dir: String,
    pub icon: String,
    pub relation: String,
    pub installed: bool,
    pub tag: String,
    /// 1 = 目录本身，2 = 目录内部，3 = 包含该目录
    pub relation_kind: i32,
}

static CACHE: OnceLock<Mutex<Option<Vec<SoftwareInfo>>>> = OnceLock::new();

fn cache() -> &'static Mutex<Option<Vec<SoftwareInfo>>> {
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn scan_installed_software() -> Result<Vec<SoftwareInfo>, String> {
    let script_path = encode_ps_script(SOFTWARE_SCRIPT);
    let icon_dir = crate::util::data_dir().join("software_icons");
    let _ = fs::create_dir_all(&icon_dir);
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path,
            "-IconDir",
            &path_to_string(&icon_dir),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&script_path);
    let output = output.map_err(|e| format!("启动 PowerShell 识别软件失败: {}", e))?;
    if output.stdout.is_empty() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "识别脚本没有返回结果".to_string()
        } else {
            err
        });
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text
        .find('{')
        .ok_or_else(|| "识别脚本没有返回 JSON".to_string())?;
    let end = text.rfind('}').unwrap_or(text.len().saturating_sub(1));
    let json = &text[start..=end.min(text.len().saturating_sub(1))];
    let parsed: ScanOutput =
        serde_json::from_str(json).map_err(|e| format!("解析软件列表失败: {}", e))?;
    let mut items = parsed.items;
    for it in &mut items {
        it.dir = clean_path_string(&it.dir);
        it.name = it.name.trim().to_string();
        it.version = it.version.trim().to_string();
        it.publisher = it.publisher.trim().to_string();
        it.source = it.source.trim().to_string();
        it.icon = it.icon.trim().trim_matches('"').to_string();
    }
    items.retain(|s| !s.name.is_empty() && !s.dir.is_empty());
    items.sort_by(|a, b| {
        b.installed
            .cmp(&a.installed)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.dir.to_lowercase().cmp(&b.dir.to_lowercase()))
    });
    Ok(items)
}

/// Loads (once) and returns all recognized software.
pub fn all() -> Vec<SoftwareInfo> {
    {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = guard.as_ref() {
            return v.clone();
        }
    }
    let scanned = scan_installed_software().unwrap_or_default();
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(scanned.clone());
    scanned
}

/// Forces a fresh scan and updates the cache on success.
pub fn reload() -> Result<Vec<SoftwareInfo>, String> {
    let scanned = scan_installed_software()?;
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(scanned.clone());
    Ok(scanned)
}

pub fn meta_text(sw: &SoftwareInfo) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !sw.version.is_empty() {
        parts.push(format!("版本 {}", sw.version));
    }
    if !sw.publisher.is_empty() {
        parts.push(sw.publisher.clone());
    }
    if parts.is_empty() {
        sw.source.clone()
    } else {
        parts.join(" · ")
    }
}

fn relation_kind(folder: &str, dir: &str) -> Option<i32> {
    if same_path(folder, dir) {
        Some(1)
    } else if is_under(folder, dir) {
        Some(2)
    } else if is_under(dir, folder) {
        Some(3)
    } else {
        None
    }
}

fn relation_text(sw: &SoftwareInfo, kind: i32) -> String {
    let base = match kind {
        1 => {
            if sw.installed {
                "这是它的安装目录"
            } else {
                "快捷方式指向的程序就在这个文件夹"
            }
        }
        2 => "位于它的目录里面",
        _ => {
            if sw.installed {
                "它安装在这个文件夹里面"
            } else {
                "它的快捷方式指向这个文件夹里的程序"
            }
        }
    };
    if sw.installed {
        format!("{} · 安装版软件的目录只读查看，禁止自动迁移", base)
    } else {
        format!("{} · 可按普通文件夹迁移（会尝试更新快捷方式）", base)
    }
}

/// Software related to the given folder: itself, inside it, or containing it.
/// Returns (display items capped at `limit`, total count).
pub fn matches_for_folder(folder: &str, limit: usize) -> (Vec<SoftwareUse>, usize) {
    let folder = clean_path_string(folder);
    if folder.is_empty() {
        return (Vec::new(), 0);
    }
    let mut all_matches: Vec<SoftwareUse> = Vec::new();
    for sw in all() {
        if let Some(kind) = relation_kind(&folder, &sw.dir) {
            all_matches.push(SoftwareUse {
                name: sw.name.clone(),
                meta: meta_text(&sw),
                dir: sw.dir.clone(),
                icon: sw.icon.clone(),
                relation: relation_text(&sw, kind),
                installed: sw.installed,
                tag: if sw.installed {
                    "安装版".to_string()
                } else {
                    "快捷方式".to_string()
                },
                relation_kind: kind,
            });
        }
    }
    all_matches.sort_by(|a, b| {
        b.installed
            .cmp(&a.installed)
            .then_with(|| a.relation_kind.cmp(&b.relation_kind))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let total = all_matches.len();
    all_matches.truncate(limit);
    (all_matches, total)
}

/// Returns the name of an installed software when `folder` is its install
/// directory or lies inside it (used to block choosing it as a migration target).
pub fn installed_dir_conflict(folder: &str) -> Option<String> {
    let folder = clean_path_string(folder);
    if folder.is_empty() {
        return None;
    }
    for sw in all() {
        if !sw.installed {
            continue;
        }
        if let Some(kind) = relation_kind(&folder, &sw.dir) {
            if kind == 1 || kind == 2 {
                return Some(sw.name);
            }
        }
    }
    None
}

/// Only installed (registry-registered) software can block migration.
pub fn installed_conflict(folder: &str) -> Option<(String, Vec<String>)> {
    let folder = clean_path_string(folder);
    if folder.is_empty() {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    let mut contains_mode = false;
    for sw in all() {
        if !sw.installed {
            continue;
        }
        if let Some(kind) = relation_kind(&folder, &sw.dir) {
            if kind == 3 {
                contains_mode = true;
            }
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&sw.name)) {
                names.push(sw.name.clone());
            }
        }
    }
    if names.is_empty() {
        return None;
    }
    let note = if contains_mode {
        format!(
            "该文件夹里包含已安装软件的目录：{}。移动上级文件夹等于整体移动已安装软件，容易导致更新、卸载、服务或注册表组件失效，因此只允许查看，禁止自动迁移。",
            summarize_names(&names)
        )
    } else {
        format!(
            "该文件夹属于已安装软件的目录：{}。这类安装版软件的目录只允许查看，禁止自动迁移，以免更新、卸载、服务或注册表组件找不到文件。",
            summarize_names(&names)
        )
    };
    Some((note, names))
}

fn summarize_names(names: &[String]) -> String {
    const MAX: usize = 4;
    if names.len() > MAX {
        format!("{} 等 {} 个软件", names[..MAX].join("、"), names.len())
    } else {
        names.join("、")
    }
}

/// Case-insensitive search over name, publisher, version, directory and source.
pub fn filter_by_query(list: &[SoftwareInfo], query: &str) -> Vec<SoftwareInfo> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return list.to_vec();
    }
    list.iter()
        .filter(|s| {
            s.name.to_lowercase().contains(&q)
                || s.publisher.to_lowercase().contains(&q)
                || s.version.to_lowercase().contains(&q)
                || s.dir.to_lowercase().contains(&q)
                || s.source.to_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relation_detects_same_inside_and_parent() {
        assert_eq!(relation_kind(r"D:\A1\Doubao", r"D:\A1\Doubao"), Some(1));
        assert_eq!(
            relation_kind(r"D:\A1\Doubao\cache", r"D:\A1\Doubao"),
            Some(2)
        );
        assert_eq!(relation_kind(r"D:\A1", r"D:\A1\Doubao"), Some(3));
        assert_eq!(relation_kind(r"D:\Other", r"D:\A1\Doubao"), None);
        assert_eq!(relation_kind(r"D:\A1\Doubao2", r"D:\A1\Doubao"), None);
    }

    #[test]
    fn installed_flag_controls_relation_text() {
        let installed = SoftwareInfo {
            name: "Demo".into(),
            dir: r"D:\A1\Doubao".into(),
            installed: true,
            ..Default::default()
        };
        let portable = SoftwareInfo {
            name: "Green".into(),
            dir: r"D:\Tools\Green".into(),
            installed: false,
            ..Default::default()
        };
        assert!(relation_text(&installed, 1).contains("禁止自动迁移"));
        assert!(relation_text(&portable, 1).contains("可按普通文件夹迁移"));
    }

    #[test]
    fn summarize_limits_names() {
        let names: Vec<String> = (1..=6).map(|i| format!("App{}", i)).collect();
        let s = summarize_names(&names);
        assert!(s.contains("等 6 个软件"));
        assert_eq!(summarize_names(&names[..2]), "App1、App2");
    }

    #[test]
    fn filter_by_query_matches_name_publisher_dir_and_source() {
        let list = vec![
            SoftwareInfo { name: "Clash Verge".into(), publisher: "Clash".into(), version: "2.0".into(), dir: r"C:\Program Files\Clash Verge".into(), source: "卸载信息".into(), ..Default::default() },
            SoftwareInfo { name: "便携工具".into(), publisher: "Demo Studio".into(), version: "1.2".into(), dir: r"D:\Tools\Portable".into(), source: "开始菜单快捷方式".into(), ..Default::default() },
        ];
        assert_eq!(filter_by_query(&list, "").len(), 2);
        assert_eq!(filter_by_query(&list, "  ").len(), 2);
        assert_eq!(filter_by_query(&list, "clash").len(), 1);
        assert_eq!(filter_by_query(&list, "demo studio").len(), 1);
        assert_eq!(filter_by_query(&list, "portable").len(), 1);
        assert_eq!(filter_by_query(&list, "快捷方式").len(), 1);
        assert_eq!(filter_by_query(&list, "1.2").len(), 1);
        assert!(filter_by_query(&list, "不存在的词").is_empty());
    }
    #[test]
    #[ignore = "scans real installed software and verifies extracted icon files (read-only)"]
    fn real_scan_extracts_software_icons() {
        let list = scan_installed_software().expect("real software scan failed");
        assert!(!list.is_empty(), "no software recognized");
        let with_icon = list
            .iter()
            .filter(|s| !s.icon.is_empty() && std::path::Path::new(&s.icon).is_file())
            .count();
        println!(
            "software={}, with_icon={}, sample={}",
            list.len(),
            with_icon,
            list.iter()
                .filter(|s| !s.icon.is_empty())
                .take(4)
                .map(|s| format!("{}:{}", s.name, s.icon))
                .collect::<Vec<_>>()
                .join(" | ")
        );
        assert!(
            with_icon > 0,
            "no software icon was extracted (software={}): {:?}",
            list.len(),
            list.iter().map(|s| &s.name).take(10).collect::<Vec<_>>()
        );
    }
}
