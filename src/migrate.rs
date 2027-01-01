use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::handles::{enumerate_file_handles, occupants_for_folder, OccupantInfo, ProcessInfo};
use crate::refs::{apply_actions, modify_config_file, scan_references, RefItem, RefMeta};
use crate::util::{
    clean_path_string, data_dir, dir_stats, display_name, drive_letter, format_size,
    free_space_bytes, is_drive_root, is_under, now_text, path_to_string, risk_info, same_path,
    timestamp_string, DirStats,
};

pub const REFERENCE_UPDATE_NOTICE: &str = "重要提示：本工具只移动文件夹本身，不会自动修改计划任务、注册表、二进制配置、数据库或快捷方式中写死的旧路径。迁移完成后，请打开相关软件确认路径是否正常，必要时手动更新引用。";

#[derive(Clone, Debug, Default)]
pub struct MigrationPlan {
    pub old_path: String,
    pub target_parent: String,
    pub new_path: String,
    pub risk_level: i32,
    pub risk_title: String,
    pub risk_note: String,
    pub structural_issues: Vec<String>,
    pub close_warnings: Vec<String>,
    pub warnings: Vec<String>,
    pub auto_refs: Vec<RefItem>,
    pub manual_refs: Vec<RefItem>,
    pub occupants: Vec<OccupantInfo>,
    pub stats: DirStats,
    pub cross_volume: bool,
    pub free_bytes: Option<u64>,
    pub eligible_for_preview: bool,
}

fn has_cross_volume(old: &str, new: &str) -> bool {
    match (drive_letter(old), drive_letter(new)) {
        (Some(a), Some(b)) => a != b,
        _ => true,
    }
}

pub fn preview_migration(
    old_path: &str,
    target_parent: &str,
    usages: &[crate::handles::FileHandleUsage],
    processes: &HashMap<u32, ProcessInfo>,
) -> MigrationPlan {
    let old_path = clean_path_string(old_path);
    let target_parent = clean_path_string(target_parent);
    let mut p = MigrationPlan {
        old_path: old_path.clone(),
        target_parent: target_parent.clone(),
        ..Default::default()
    };
    let (lvl, title, note) = risk_info(&old_path);
    p.risk_level = lvl;
    p.risk_title = title;
    p.risk_note = note;
    if !Path::new(&old_path).is_dir() {
        p.structural_issues
            .push("原文件夹不存在或不是文件夹".into());
    }
    if target_parent.is_empty() {
        p.structural_issues.push("还没有选择目标位置".into());
        p.eligible_for_preview = false;
        return p;
    }
    let name = display_name(&old_path);
    if name.is_empty() || name.contains(':') {
        p.structural_issues.push("无法取得有效的文件夹名称".into());
    }
    let new_path = path_to_string(&Path::new(&target_parent).join(&name));
    p.new_path = new_path.clone();
    if !Path::new(&target_parent).is_dir() {
        p.structural_issues
            .push("目标位置不存在或不是文件夹".into());
    } else if is_drive_root(&target_parent) {
        p.warnings
            .push("目标是磁盘根目录，请确认你清楚要放在这里".into());
    }
    if let Some(reason) = crate::util::target_parent_block_reason(&target_parent) {
        p.structural_issues.push(reason);
    }
    if target_parent.to_lowercase().contains("onedrive") {
        p.warnings.push(
            "目标位置在 OneDrive 同步目录内，迁移后可能触发云同步或文件被占用，请确认后再继续".into(),
        );
    }
    if same_path(&old_path, &new_path) {
        p.structural_issues.push("目标位置与原位置相同".into());
    }
    if is_under(&new_path, &old_path) || is_under(&old_path, &new_path) {
        p.structural_issues
            .push("不能把文件夹移动到它自己内部或父级冲突的位置".into());
    }
    if Path::new(&new_path).exists() && !same_path(&old_path, &new_path) {
        p.structural_issues
            .push(format!("目标位置已存在同名文件夹: {}", new_path));
    }
    if new_path.chars().count() > 235 {
        p.structural_issues
            .push("目标路径过长（超过 235 个字符），可能导致程序无法访问".into());
    }
    p.cross_volume = has_cross_volume(&old_path, &new_path);
    match dir_stats(Path::new(&old_path)) {
        Ok(stats) => {
            if stats.errors > 0 {
                p.structural_issues.push(format!(
                    "有 {} 个文件/目录无法读取（可能权限不足），为避免复制不完整已禁止迁移",
                    stats.errors
                ));
            }
            if stats.symlinks > 0 {
                p.structural_issues.push(format!(
                    "文件夹内包含 {} 个符号链接/目录联接，首版为避免风险不支持自动迁移",
                    stats.symlinks
                ));
            }
            if p.cross_volume {
                if let Some(free) = free_space_bytes(&new_path) {
                    p.free_bytes = Some(free);
                    if free < stats.bytes.saturating_add(64 * 1024 * 1024) {
                        p.structural_issues.push(format!(
                            "目标磁盘剩余空间不足：需要约 {}，可用约 {}",
                            format_size(stats.bytes),
                            format_size(free)
                        ));
                    }
                }
            }
            p.stats = stats;
        }
        Err(e) => p.structural_issues.push(e),
    }
    p.occupants = occupants_for_folder(&old_path, usages, processes);
    if !p.occupants.is_empty() {
        p.close_warnings.push(format!(
            "检测到 {} 个程序正在占用该文件夹：{}",
            p.occupants.len(),
            p.occupants
                .iter()
                .map(|o| format!("{} (PID {})", o.name, o.pid))
                .collect::<Vec<_>>()
                .join("、")
        ));
        p.close_warnings
            .push("请先关闭这些程序，再回来继续。本工具不会自动结束任何进程。".into());
    }
    let refs = scan_references(&old_path);
    for r in refs {
        if r.auto {
            p.auto_refs.push(r);
        } else {
            p.manual_refs.push(r);
        }
    }
    if !p.auto_refs.is_empty() {
        p.close_warnings.push(format!(
            "发现 {} 条可修改的路径引用；修改前请先关闭引用它的相关程序，避免程序退出时把旧路径写回去。",
            p.auto_refs.len()
        ));
    }
    if !p.manual_refs.is_empty() {
        p.warnings.push(format!(
            "另有 {} 条引用仅提示、不会自动修改（计划任务或无法确认的内容），迁移后需你手动检查。",
            p.manual_refs.len()
        ));
    }
    p.eligible_for_preview = p.risk_level < 2 && p.structural_issues.is_empty();
    p
}

/// Previews several folders migrating into the same target parent, adding cross-folder
/// conflict checks (duplicate names, nested selections, aggregated free space).
pub fn preview_batch(
    folders: &[String],
    target_parent: &str,
    usages: &[crate::handles::FileHandleUsage],
    processes: &HashMap<u32, ProcessInfo>,
) -> Vec<MigrationPlan> {
    let target_parent = clean_path_string(target_parent);
    let mut plans: Vec<MigrationPlan> = folders
        .iter()
        .map(|f| preview_migration(f, &target_parent, usages, processes))
        .collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for p in &plans {
        *counts.entry(p.new_path.to_lowercase()).or_insert(0) += 1;
    }
    for i in 0..plans.len() {
        let key = plans[i].new_path.to_lowercase();
        if counts.get(&key).copied().unwrap_or(0) > 1 {
            plans[i]
                .structural_issues
                .push("所选文件夹中有同名文件夹，迁移后会冲突到同一个位置".into());
        }
        for j in 0..plans.len() {
            if i == j {
                continue;
            }
            let other = plans[j].old_path.clone();
            if is_under(&plans[i].old_path, &other) {
                plans[i].structural_issues.push(format!(
                    "它与同时选中的 {} 是包含关系，不能一起迁移",
                    other
                ));
            } else if is_under(&plans[i].new_path, &other) {
                plans[i].structural_issues.push(format!(
                    "新位置位于同时选中的 {} 内部，不能一起迁移",
                    other
                ));
            }
        }
    }
    // Aggregated free-space check per target drive.
    let mut need: HashMap<char, u64> = HashMap::new();
    for p in &plans {
        if p.cross_volume {
            if let Some(d) = drive_letter(&p.new_path) {
                *need.entry(d).or_insert(0) += p.stats.bytes;
            }
        }
    }
    for (drive, bytes) in need {
        let probe = plans
            .iter()
            .find(|p| p.cross_volume && drive_letter(&p.new_path) == Some(drive));
        if let Some(p0) = probe {
            if let Some(free) = free_space_bytes(&p0.new_path) {
                if free < bytes.saturating_add(64 * 1024 * 1024) {
                    let msg = format!(
                        "目标磁盘（{}:）剩余空间不足以放下本次批量选中的全部文件夹：合计需要约 {}，可用约 {}",
                        drive,
                        format_size(bytes),
                        format_size(free)
                    );
                    for p in plans.iter_mut() {
                        if drive_letter(&p.new_path) == Some(drive) {
                            p.structural_issues.push(msg.clone());
                        }
                    }
                }
            }
        }
    }
    for p in plans.iter_mut() {
        p.eligible_for_preview = p.risk_level < 2 && p.structural_issues.is_empty();
    }
    plans
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct FileBackup {
    pub original_path: String,
    pub backup_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RegistryBackup {
    pub meta: RefMeta,
    pub new_data: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct LastReceipt {
    pub timestamp: String,
    pub old_path: String,
    pub new_path: String,
    pub cross_volume: bool,
    pub changed: Vec<String>,
    pub manual_refs: Vec<String>,
    pub file_backups: Vec<FileBackup>,
    pub registry_backups: Vec<RegistryBackup>,
    pub log_dir: String,
    pub warnings: Vec<String>,
    pub undone: bool,
    /// True when a cross-volume migration could not fully delete the old folder.
    /// Undo may then clean the leftover only after proving every leftover entry
    /// is an identical copy of something already present at the new path.
    #[serde(default)]
    pub source_cleanup_incomplete: bool,
}

fn receipt_path() -> PathBuf {
    data_dir().join("last_receipt.json")
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct HistoryItem {
    pub timestamp: String,
    pub old_path: String,
    pub new_path: String,
    pub changed_count: usize,
    pub manual_count: usize,
    pub undone: bool,
    pub cross_volume: bool,
    pub log_dir: String,
    pub hidden: bool,
}

/// Lists past migrations (from logs/*/receipt.json), newest first.
/// Hidden records are included with `hidden = true` so the UI can show them greyed out and restore them one by one.
pub fn list_history(limit: usize) -> Vec<HistoryItem> {
    let logs = data_dir().join("logs");
    let mut out: Vec<HistoryItem> = Vec::new();
    if let Ok(rd) = fs::read_dir(&logs) {
        for e in rd.flatten() {
            let p = e.path().join("receipt.json");
            let Ok(txt) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(r) = serde_json::from_str::<LastReceipt>(&txt) else {
                continue;
            };
            let hidden = e.path().join("hidden.txt").exists();
            out.push(HistoryItem {
                timestamp: r.timestamp.clone(),
                old_path: r.old_path.clone(),
                new_path: r.new_path.clone(),
                changed_count: r.changed.len(),
                manual_count: r.manual_refs.len(),
                undone: r.undone,
                cross_volume: r.cross_volume,
                log_dir: r.log_dir.clone(),
                hidden,
            });
        }
    }
    out.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    out.truncate(limit);
    out
}

/// Removes a migration record from the history list.
/// Only hides the entry (writes a marker file); the log folder, report and reference backups are kept on disk.
pub fn hide_history_item(log_dir: &str) -> Result<(), String> {
    let dir = Path::new(log_dir);
    if !dir.is_dir() {
        return Err("该记录的日志文件夹已不存在".into());
    }
    fs::write(dir.join("hidden.txt"), b"removed from history\r\n")
        .map_err(|e| format!("移除记录失败: {}", e))
}

/// Hides every migration record from the history list (writes hidden.txt in each log dir).
/// Log folders, reports, reference backups and the undo stack are left untouched.
pub fn hide_all_history() -> Result<usize, String> {
    let logs = data_dir().join("logs");
    if !logs.is_dir() {
        return Ok(0);
    }
    let rd = fs::read_dir(&logs).map_err(|e| format!("读取迁移记录失败: {}", e))?;
    let mut hidden = 0usize;
    for e in rd.flatten() {
        let dir = e.path();
        if !dir.is_dir() || !dir.join("receipt.json").is_file() || dir.join("hidden.txt").exists() {
            continue;
        }
        fs::write(dir.join("hidden.txt"), b"removed from history\r\n")
            .map_err(|e| format!("清空记录失败: {}", e))?;
        hidden += 1;
    }
    Ok(hidden)
}

/// Counts migration logs currently hidden from the history list.
pub fn hidden_history_count() -> usize {
    hidden_history_count_in(&data_dir().join("logs"))
}

fn hidden_history_count_in(logs: &Path) -> usize {
    let Ok(rd) = fs::read_dir(logs) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            let dir = e.path();
            dir.is_dir() && dir.join("receipt.json").is_file() && dir.join("hidden.txt").exists()
        })
        .count()
}

/// Restores every hidden migration record to the history list (removes `hidden.txt` markers).
pub fn restore_hidden_history() -> Result<usize, String> {
    restore_hidden_history_in(&data_dir().join("logs"))
}

fn restore_hidden_history_in(logs: &Path) -> Result<usize, String> {
    if !logs.is_dir() {
        return Ok(0);
    }
    let rd = fs::read_dir(logs).map_err(|e| format!("读取迁移记录失败: {}", e))?;
    let mut restored = 0usize;
    for e in rd.flatten() {
        let dir = e.path();
        let marker = dir.join("hidden.txt");
        if !dir.is_dir() || !dir.join("receipt.json").is_file() || !marker.exists() {
            continue;
        }
        fs::remove_file(&marker).map_err(|e| format!("恢复记录失败: {}", e))?;
        restored += 1;
    }
    Ok(restored)
}

/// Restores one hidden migration record to the history list (removes its `hidden.txt` marker).
pub fn restore_hidden_item(log_dir: &str) -> Result<bool, String> {
    let dir = Path::new(log_dir);
    if !dir.is_dir() {
        return Err("该记录的日志文件夹已不存在".into());
    }
    if !dir.join("receipt.json").is_file() {
        return Err("这条迁移记录缺少凭据文件，无法恢复".into());
    }
    let marker = dir.join("hidden.txt");
    if !marker.exists() {
        return Ok(false);
    }
    fs::remove_file(&marker).map_err(|e| format!("恢复记录失败: {}", e))?;
    Ok(true)
}

/// Result of clearing the user data directory. Files that could not be removed are listed
/// while the rest of the directory is still cleaned.
#[derive(Clone, Debug, Default)]
pub struct ClearDataReport {
    pub removed_entries: u64,
    pub failed_paths: Vec<String>,
}

/// Deletes all contents of the user data directory (logs, reports, backups, undo stack, cache, settings).
/// The directory itself is kept so the running app can keep working and can recreate files normally.
pub fn clear_all_user_data() -> Result<ClearDataReport, String> {
    let dir = data_dir();
    clear_dir_contents(&dir)
}

fn clear_readonly(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    let mut perms = meta.permissions();
    if !perms.readonly() {
        return false;
    }
    perms.set_readonly(false);
    fs::set_permissions(path, perms).is_ok()
}

fn remove_path_robust(path: &Path, failed: &mut Vec<String>) -> bool {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        Err(e) => {
            failed.push(format!("{}: {}", path.display(), e));
            return false;
        }
    };
    if meta.file_type().is_dir() {
        let rd = match fs::read_dir(path) {
            Ok(rd) => rd,
            Err(_) => {
                let _ = clear_readonly(path);
                match fs::read_dir(path) {
                    Ok(rd) => rd,
                    Err(e) => {
                        failed.push(format!("{}: {}", path.display(), e));
                        return false;
                    }
                }
            }
        };
        let mut all_ok = true;
        for entry in rd {
            match entry {
                Ok(e) => {
                    if !remove_path_robust(&e.path(), failed) {
                        all_ok = false;
                    }
                }
                Err(e) => {
                    failed.push(format!("{}: {}", path.display(), e));
                    all_ok = false;
                }
            }
        }
        if !all_ok {
            return false;
        }
        if fs::remove_dir(path).is_ok() {
            return true;
        }
        let _ = clear_readonly(path);
        match fs::remove_dir(path) {
            Ok(()) => true,
            Err(e) => {
                failed.push(format!("{}: {}", path.display(), e));
                false
            }
        }
    } else {
        if fs::remove_file(path).is_ok() {
            return true;
        }
        let _ = clear_readonly(path);
        match fs::remove_file(path) {
            Ok(()) => true,
            Err(e) => {
                failed.push(format!("{}: {}", path.display(), e));
                false
            }
        }
    }
}

fn clear_dir_contents(dir: &Path) -> Result<ClearDataReport, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("读取数据目录失败: {}", e))?;
    let mut report = ClearDataReport::default();
    for e in rd {
        let e = e.map_err(|err| format!("读取数据目录项失败: {}", err))?;
        let path = e.path();
        let mut failed = Vec::new();
        if remove_path_robust(&path, &mut failed) {
            report.removed_entries += 1;
        } else {
            report.failed_paths.extend(failed);
        }
    }
    Ok(report)
}

/// Re-scans references that still point at a migrated folder's old location and rewrites
/// the auto-fixable ones (shortcuts, registry, env vars, config files) to its current
/// location. Backups are written under `<log_dir>/repair-<timestamp>/backups`.
pub fn repair_references(log_dir: &str) -> Result<String, String> {
    let dir = Path::new(log_dir);
    if !dir.is_dir() {
        return Err("该记录的日志文件夹已不存在".into());
    }
    let txt = fs::read_to_string(dir.join("receipt.json"))
        .map_err(|_| "无法读取这条迁移记录的凭据文件".to_string())?;
    let r: LastReceipt =
        serde_json::from_str(&txt).map_err(|_| "这条迁移记录的凭据文件已损坏".to_string())?;
    if r.old_path.is_empty() || r.new_path.is_empty() {
        return Err("这条迁移记录的路径信息不完整，无法修复引用。".into());
    }
    if r.undone {
        return Err("这条记录已经撤销，文件夹已回到原位置，不需要修复引用。".into());
    }
    if !Path::new(&r.new_path).is_dir() {
        return Err(format!(
            "现位置不存在，无法把引用修复过去：{}。请先把文件夹找回或移回这个位置。",
            r.new_path
        ));
    }
    if !r.old_path.is_empty() && Path::new(&r.old_path).exists() {
        return Err(format!(
            "原位置现在又存在同名文件或文件夹，无法确认引用应该指向哪里，已停止修复：{}",
            r.old_path
        ));
    }
    let refs = scan_references(&r.old_path);
    let auto_refs: Vec<RefItem> = refs.into_iter().filter(|x| x.auto).collect();
    if auto_refs.is_empty() {
        return Ok("没有发现仍指向原位置、且可以自动修复的引用，不需要修复。".into());
    }
    let ts = timestamp_string();
    let repair_dir = dir.join(format!("repair-{}", ts));
    let backup_dir = repair_dir.join("backups");
    fs::create_dir_all(&backup_dir).map_err(|e| format!("创建修复备份目录失败: {}", e))?;
    let prep = prepare_backups(&r.old_path, &r.new_path, &auto_refs, &backup_dir)?;
    let mut done: Vec<String> = Vec::new();
    if !prep.ps_actions.is_empty() {
        match apply_actions(&r.old_path, &r.new_path, &prep.ps_actions) {
            Ok(items) => done.extend(items),
            Err(e) => {
                let rb = rollback_refs(&r.old_path, &prep);
                let extra = if rb.is_empty() {
                    String::new()
                } else {
                    format!("；回滚异常：{}", rb.join("；"))
                };
                return Err(format!("修复引用失败，已回滚：{}{}", e, extra));
            }
        }
    }
    for cfg in &prep.config_refs {
        match modify_config_file(&cfg.meta.path, &r.old_path, &r.new_path) {
            Ok(0) => {}
            Ok(n) => done.push(format!("配置文件: {}（{} 处）", cfg.meta.path, n)),
            Err(e) => {
                let rb = rollback_refs(&r.old_path, &prep);
                let extra = if rb.is_empty() {
                    String::new()
                } else {
                    format!("；回滚异常：{}", rb.join("；"))
                };
                return Err(format!("修复引用失败，已回滚：{}{}", e, extra));
            }
        }
    }
    let repair_log = repair_dir.join("repair.txt");
    let body = format!(
        "修复引用时间: {}\r\n原位置: {}\r\n现位置: {}\r\n已修复 {} 条：\r\n{}\r\n",
        ts,
        r.old_path,
        r.new_path,
        done.len(),
        done.join("\r\n")
    );
    let _ = fs::write(&repair_log, body);
    if done.is_empty() {
        return Ok("没有需要写入的引用，未改动任何配置。".into());
    }
    let mut msg = format!(
        "已把 {} 条仍指向原位置的引用修复到现位置：\n\n{}",
        done.len(),
        done.join("\n")
    );
    if !prep.file_backups.is_empty() || !prep.registry_backups.is_empty() {
        msg.push_str(&format!("\n\n修改前备份保存在：{}", path_to_string(&backup_dir)));
    }
    Ok(msg)
}

pub fn report_file(log_dir: &str) -> PathBuf {
    Path::new(log_dir).join("report.txt")
}

pub fn load_last_receipt() -> Option<LastReceipt> {
    let txt = fs::read_to_string(receipt_path()).ok()?;
    serde_json::from_str::<LastReceipt>(&txt).ok()
}

fn save_receipt(r: &LastReceipt) -> Result<(), String> {
    let p = receipt_path();
    fs::write(&p, serde_json::to_vec_pretty(r).map_err(|e| e.to_string())?)
        .map_err(|e| format!("保存迁移凭据失败: {}", e))
}

fn batch_receipt_path() -> PathBuf {
    data_dir().join("last_batch.json")
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct UndoGroup {
    receipts: Vec<LastReceipt>,
}

fn undo_stack_path() -> PathBuf {
    data_dir().join("undo_stack.json")
}

fn save_undo_stack(stack: &[UndoGroup]) -> Result<(), String> {
    let p = undo_stack_path();
    fs::write(
        &p,
        serde_json::to_vec_pretty(stack).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("保存撤销记录失败: {}", e))
}

fn read_undo_stack_raw() -> Option<Vec<UndoGroup>> {
    let bytes = fs::read(undo_stack_path()).ok()?;
    serde_json::from_slice::<Vec<UndoGroup>>(&bytes).ok()
}

/// Loads the multi-step undo stack. Older installations only had `last_batch.json`
/// and `last_receipt.json`; those are converted on first read so pending undos survive.
fn load_undo_stack() -> Vec<UndoGroup> {
    if let Some(mut stack) = read_undo_stack_raw() {
        stack.retain(|g| g.receipts.iter().any(|r| !r.undone));
        return stack;
    }
    let mut stack: Vec<UndoGroup> = Vec::new();
    let legacy_batch = fs::read(batch_receipt_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<LastReceipt>>(&b).ok())
        .unwrap_or_default();
    if legacy_batch.iter().any(|r| !r.undone) {
        stack.push(UndoGroup {
            receipts: legacy_batch,
        });
    } else if let Some(r) = load_last_receipt() {
        if !r.undone {
            stack.push(UndoGroup {
                receipts: vec![r],
            });
        }
    }
    if !stack.is_empty() {
        let _ = save_undo_stack(&stack);
    }
    stack
}

fn push_undo_group(receipts: &[LastReceipt]) -> Result<(), String> {
    if receipts.is_empty() {
        return Ok(());
    }
    let mut stack = load_undo_stack();
    stack.retain(|g| g.receipts.iter().any(|r| !r.undone));
    stack.push(UndoGroup {
        receipts: receipts.to_vec(),
    });
    save_undo_stack(&stack)
}

/// Receipts of the most recent undoable operation (single migration or batch).
/// May contain already-undone receipts if a batch undo stopped halfway.
pub fn latest_undo_group() -> Vec<LastReceipt> {
    load_undo_stack()
        .last()
        .map(|g| g.receipts.clone())
        .unwrap_or_default()
}

/// True when there is any migration (single or batch) that can still be undone.
pub fn has_pending_undo() -> bool {
    load_undo_stack()
        .iter()
        .any(|g| g.receipts.iter().any(|r| !r.undone))
}

fn append_log(log_dir: &str, line: &str) {
    let p = Path::new(log_dir).join("report.txt");
    let _ = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .and_then(|mut f| {
            use std::io::Write;
            writeln!(f, "[{}] {}", now_text(), line)
        });
}

pub type ProgressSink<'a> = &'a (dyn Fn(&str, u64, u64) + Send + Sync);

fn copy_tree(src: &Path, dst: &Path, progress: ProgressSink, total: u64) -> Result<(), String> {
    use std::time::{Duration, Instant};
    fs::create_dir_all(dst).map_err(|e| format!("创建目标目录失败 {}: {}", dst.display(), e))?;
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    let mut done: u64 = 0;
    let mut last = Instant::now();
    progress("正在复制到新位置", 0, total);
    while let Some((s, d)) = stack.pop() {
        let rd = fs::read_dir(&s).map_err(|e| format!("读取目录失败 {}: {}", s.display(), e))?;
        for entry in rd {
            let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
            let sp = entry.path();
            let dp = d.join(entry.file_name());
            // Directory-entry metadata is cached on Windows: no extra open per file.
            let md = entry
                .metadata()
                .map_err(|e| format!("读取元数据失败: {}", e))?;
            if md.file_type().is_symlink() {
                return Err(format!("复制时发现符号链接，已中止: {}", sp.display()));
            }
            if md.is_dir() {
                fs::create_dir_all(&dp)
                    .map_err(|e| format!("创建目录失败 {}: {}", dp.display(), e))?;
                stack.push((sp, dp));
            } else if md.is_file() {
                fs::copy(&sp, &dp).map_err(|e| {
                    format!("复制文件失败 {} -> {}: {}", sp.display(), dp.display(), e)
                })?;
                done = done.saturating_add(md.len());
                if last.elapsed() >= Duration::from_millis(150) {
                    progress("正在复制到新位置", done.min(total), total);
                    last = Instant::now();
                }
            }
        }
    }
    progress("正在复制到新位置", total, total);
    Ok(())
}

type TreeSnapshot = (BTreeSet<String>, BTreeMap<String, u64>);

fn collect_tree(root: &Path) -> Result<TreeSnapshot, String> {
    let mut dirs = BTreeSet::new();
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd =
            fs::read_dir(&dir).map_err(|e| format!("校验读取失败 {}: {}", dir.display(), e))?;
        for entry in rd.flatten() {
            let p = entry.path();
            let md = entry.metadata().map_err(|e| e.to_string())?;
            if md.file_type().is_symlink() {
                return Err(format!("校验发现符号链接: {}", p.display()));
            }
            let rel = p
                .strip_prefix(root)
                .map(|r| path_to_string(r))
                .unwrap_or_else(|_| p.to_string_lossy().to_string());
            if md.is_dir() {
                dirs.insert(rel);
                stack.push(p);
            } else {
                files.insert(rel, md.len());
            }
        }
    }
    Ok((dirs, files))
}

fn read_filled(f: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0usize;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

fn files_equal(a: &Path, b: &Path) -> std::io::Result<bool> {
    let mut fa = fs::File::open(a)?;
    let mut fb = fs::File::open(b)?;
    let mut ba = [0u8; 64 * 1024];
    let mut bb = [0u8; 64 * 1024];
    loop {
        let na = read_filled(&mut fa, &mut ba)?;
        let nb = read_filled(&mut fb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

fn verify_copy(src: &Path, dst: &Path, progress: Option<ProgressSink>) -> Result<(), String> {
    let noop = |_: &str, _: u64, _: u64| {};
    let progress: ProgressSink = match &progress {
        Some(p) => *p,
        None => &noop,
    };
    let (dirs_a, a) = collect_tree(src)?;
    let (dirs_b, b) = collect_tree(dst)?;
    if let Some(d) = dirs_a.difference(&dirs_b).next() {
        return Err(format!("复制校验失败：目标缺少文件夹 {}", d));
    }
    if let Some(d) = dirs_b.difference(&dirs_a).next() {
        return Err(format!("复制校验失败：目标多出文件夹 {}", d));
    }
    if a.len() != b.len() {
        return Err(format!(
            "复制校验失败：原目录 {} 个文件，目标目录 {} 个文件",
            a.len(),
            b.len()
        ));
    }
    for (k, va) in &a {
        match b.get(k) {
            Some(vb) if va == vb => {}
            Some(vb) => {
                return Err(format!(
                    "复制校验失败：文件大小不一致 {}（{} != {}）",
                    k, va, vb
                ))
            }
            None => return Err(format!("复制校验失败：目标缺少文件 {}", k)),
        }
    }
    let total: u64 = a.values().sum();
    let mut checked: u64 = 0;
    let mut last = std::time::Instant::now();
    progress("正在逐文件核对复制内容", 0, total);
    for (k, size) in &a {
        let ap = src.join(k);
        let bp = dst.join(k);
        match files_equal(&ap, &bp) {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!("复制校验失败：文件内容不一致 {}", k));
            }
            Err(e) => {
                return Err(format!("复制校验失败：读取文件核对内容失败 {}: {}", k, e));
            }
        }
        checked = checked.saturating_add(*size);
        if last.elapsed() >= std::time::Duration::from_millis(150) {
            progress("正在逐文件核对复制内容", checked.min(total), total);
            last = std::time::Instant::now();
        }
    }
    progress("正在逐文件核对复制内容", total, total);
    Ok(())
}

/// Before undo deletes an old folder left behind by an interrupted cross-volume
/// cleanup, every leftover directory/file must be present and identical at the
/// verified new location. This prevents deleting anything the user added later.
fn verify_old_remnants_are_duplicates(old: &Path, new: &Path) -> Result<(), String> {
    let (dirs_old, files_old) = collect_tree(old)?;
    let (dirs_new, files_new) = collect_tree(new)?;
    for d in &dirs_old {
        if !dirs_new.contains(d) {
            return Err(format!("原位置残留目录包含新位置没有的文件夹：{}", d));
        }
    }
    for (k, size) in &files_old {
        let Some(new_size) = files_new.get(k) else {
            return Err(format!("原位置残留目录包含新位置没有的文件：{}", k));
        };
        if size != new_size {
            return Err(format!("原位置残留文件与新位置大小不同：{}", k));
        }
        let same = files_equal(&old.join(k), &new.join(k))
            .map_err(|e| format!("无法读取原位置残留文件 {} 核对内容：{}", k, e))?;
        if !same {
            return Err(format!("原位置残留文件与新位置内容不同：{}", k));
        }
    }
    Ok(())
}

struct PreparedBackups {
    file_backups: Vec<FileBackup>,
    registry_backups: Vec<RegistryBackup>,
    ps_actions: Vec<serde_json::Value>,
    config_refs: Vec<RefItem>,
}

fn backup_file(
    original: &Path,
    backup_dir: &Path,
    idx: usize,
    tag: &str,
) -> Result<FileBackup, String> {
    let name = original
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let safe_name: String = name
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let bp = backup_dir.join(format!("{}_{}_{}", tag, idx, safe_name));
    fs::copy(original, &bp).map_err(|e| format!("备份失败 {}: {}", original.display(), e))?;
    Ok(FileBackup {
        original_path: path_to_string(original),
        backup_path: path_to_string(&bp),
    })
}

fn prepare_backups(
    old_path: &str,
    new_path: &str,
    auto_refs: &[RefItem],
    backup_dir: &Path,
) -> Result<PreparedBackups, String> {
    let mut out = PreparedBackups {
        file_backups: Vec::new(),
        registry_backups: Vec::new(),
        ps_actions: Vec::new(),
        config_refs: Vec::new(),
    };
    for (i, r) in auto_refs.iter().enumerate() {
        match r.meta.rtype.as_str() {
            "shortcut" => {
                let p = Path::new(&r.meta.path);
                if !p.is_file() {
                    continue;
                }
                let fb = backup_file(p, backup_dir, i, "shortcut")?;
                out.file_backups.push(fb);
                out.ps_actions.push(serde_json::json!({
                    "type": "shortcut",
                    "path": r.meta.path,
                }));
            }
            "registry" => {
                let (new_data, changed) =
                    crate::util::replace_path_in_text(&r.meta.old_data, old_path, new_path);
                if changed == 0 {
                    continue;
                }
                out.registry_backups.push(RegistryBackup {
                    meta: r.meta.clone(),
                    new_data: new_data.clone(),
                });
                out.ps_actions.push(serde_json::json!({
                    "type": "registry",
                    "hive": r.meta.hive,
                    "key": r.meta.key,
                    "value_name": r.meta.value_name,
                    "value_kind": r.meta.value_kind,
                    "new_data": new_data,
                }));
            }
            "env" => {
                let (new_data, changed) =
                    crate::util::replace_path_in_text(&r.meta.old_data, old_path, new_path);
                if changed == 0 {
                    continue;
                }
                out.registry_backups.push(RegistryBackup {
                    meta: r.meta.clone(),
                    new_data: new_data.clone(),
                });
                out.ps_actions.push(serde_json::json!({
                    "type": "env",
                    "scope": r.meta.scope,
                    "name": r.meta.name,
                    "value_kind": r.meta.value_kind,
                    "new_data": new_data,
                }));
            }
            "file" => {
                let p = Path::new(&r.meta.path);
                if !p.is_file() {
                    continue;
                }
                let fb = backup_file(p, backup_dir, i, "config")?;
                out.file_backups.push(fb);
                out.config_refs.push(r.clone());
            }
            _ => {}
        }
    }
    Ok(out)
}

fn restore_file_backups(backups: &[FileBackup]) -> Vec<String> {
    let mut errors = Vec::new();
    for b in backups.iter().rev() {
        if let Err(e) = fs::copy(&b.backup_path, &b.original_path) {
            errors.push(format!("恢复文件失败 {}: {}", b.original_path, e));
        }
    }
    errors
}

fn restore_registry_backups(old_path: &str, backups: &[RegistryBackup]) -> Vec<String> {
    let mut actions = Vec::new();
    for b in backups.iter().rev() {
        match b.meta.rtype.as_str() {
            "registry" => actions.push(serde_json::json!({
                "type": "registry",
                "hive": b.meta.hive,
                "key": b.meta.key,
                "value_name": b.meta.value_name,
                "value_kind": b.meta.value_kind,
                "new_data": b.meta.old_data,
            })),
            "env" => actions.push(serde_json::json!({
                "type": "env",
                "scope": b.meta.scope,
                "name": b.meta.name,
                "value_kind": b.meta.value_kind,
                "new_data": b.meta.old_data,
            })),
            _ => {}
        }
    }
    if actions.is_empty() {
        return vec![];
    }
    match apply_actions(old_path, old_path, &actions) {
        Ok(_) => vec![],
        Err(e) => vec![format!("恢复注册表/环境变量失败: {}", e)],
    }
}

fn rollback_refs(old_path: &str, prep: &PreparedBackups) -> Vec<String> {
    let mut errs = Vec::new();
    let reverse: Vec<serde_json::Value> = prep
        .registry_backups
        .iter()
        .rev()
        .map(|b| match b.meta.rtype.as_str() {
            "registry" => serde_json::json!({
                "type": "registry", "hive": b.meta.hive, "key": b.meta.key,
                "value_name": b.meta.value_name, "value_kind": b.meta.value_kind,
                "new_data": b.meta.old_data,
            }),
            "env" => serde_json::json!({
                "type": "env", "scope": b.meta.scope, "name": b.meta.name,
                "value_kind": b.meta.value_kind,
                "new_data": b.meta.old_data,
            }),
            _ => serde_json::Value::Null,
        })
        .filter(|v| !v.is_null())
        .collect();
    if !reverse.is_empty() {
        if let Err(e) = apply_actions(old_path, old_path, &reverse) {
            errs.push(format!("恢复注册表/环境变量失败: {}", e));
        }
    }
    errs.extend(restore_file_backups(&prep.file_backups));
    errs
}

fn rollback_after_ref_failure(
    log_dir: &str,
    old_path: &str,
    new_path: &str,
    cross: bool,
    prep: &PreparedBackups,
    stage: &str,
    err: &str,
) -> String {
    let mut rb_errs = rollback_refs(old_path, prep);
    if cross {
        if fs::remove_dir_all(new_path).is_err() {
            rb_errs.push("清理已复制的新目录失败，请手动检查".into());
        }
    } else if fs::rename(new_path, old_path).is_err() {
        rb_errs.push("新目录无法移回原位置，请手动检查".into());
    }
    append_log(log_dir, &format!("{}，已回滚: {}", stage, err));
    let suffix = if rb_errs.is_empty() {
        String::new()
    } else {
        format!("；回滚异常: {}", rb_errs.join("；"))
    };
    format!("{}，已恢复原状：{}{}", stage, err, suffix)
}

fn log_ref_list(log_dir: &str, title: &str, refs: &[RefItem]) {
    append_log(log_dir, title);
    if refs.is_empty() {
        append_log(log_dir, "  (无)");
    }
    for r in refs {
        append_log(
            log_dir,
            &format!(
                "  [{}] {} | {} | {}",
                if r.auto {
                    "可自动修改"
                } else {
                    "仅提示"
                },
                r.kind,
                r.source,
                r.snippet
            ),
        );
    }
}

/// Runs the migration. `progress(stage, done_bytes, total_bytes)` is called from the
/// worker thread; `total_bytes == 0` means the stage has no measurable percentage.
pub fn execute_migration_with_progress(
    old_path: &str,
    target_parent: &str,
    progress: Option<ProgressSink>,
) -> Result<LastReceipt, String> {
    execute_migration_core(old_path, target_parent, progress, true)
}

fn execute_migration_core(
    old_path: &str,
    target_parent: &str,
    progress: Option<ProgressSink>,
    record_undo: bool,
) -> Result<LastReceipt, String> {
    let noop = |_: &str, _: u64, _: u64| {};
    let progress: ProgressSink = match &progress {
        Some(p) => *p,
        None => &noop,
    };
    let old_path = clean_path_string(old_path);
    let target_parent = clean_path_string(target_parent);
    let (level, _, _) = risk_info(&old_path);
    if level >= 2 {
        return Err("受保护的目录（系统/用户核心目录或已安装软件目录），禁止迁移".into());
    }
    if !Path::new(&old_path).is_dir() {
        return Err("原文件夹不存在".into());
    }
    if target_parent.is_empty() || !Path::new(&target_parent).is_dir() {
        return Err("目标位置不存在".into());
    }
    if let Some(reason) = crate::util::target_parent_block_reason(&target_parent) {
        return Err(reason);
    }
    let name = display_name(&old_path);
    let new_path = path_to_string(&Path::new(&target_parent).join(&name));
    if same_path(&old_path, &new_path) {
        return Err("目标位置与原位置相同".into());
    }
    if is_under(&new_path, &old_path) || is_under(&old_path, &new_path) {
        return Err("目标位置与原位置存在包含冲突".into());
    }
    if Path::new(&new_path).exists() {
        return Err(format!("目标位置已存在同名文件夹: {}", new_path));
    }
    if new_path.chars().count() > 235 {
        return Err("目标路径过长".into());
    }
    let stats = dir_stats(Path::new(&old_path))?;
    if stats.errors > 0 {
        return Err(format!("有 {} 个路径无法读取，已禁止迁移", stats.errors));
    }
    if stats.symlinks > 0 {
        return Err(format!(
            "包含 {} 个符号链接/目录联接，首版不支持迁移",
            stats.symlinks
        ));
    }
    let cross = has_cross_volume(&old_path, &new_path);
    if cross {
        if let Some(free) = free_space_bytes(&new_path) {
            if free < stats.bytes.saturating_add(64 * 1024 * 1024) {
                return Err(format!(
                    "目标磁盘剩余空间不足：需要约 {}，可用约 {}",
                    format_size(stats.bytes),
                    format_size(free)
                ));
            }
        }
    }

    // Re-scan occupancy immediately before touching anything.
    progress("正在检查占用与路径引用", 0, 0);
    let (usages, procs) = enumerate_file_handles()?;
    let occupants = occupants_for_folder(&old_path, &usages, &procs);
    if !occupants.is_empty() {
        return Err(format!(
            "仍有程序正在占用该文件夹，已停止迁移：{}。请关闭这些程序后再试。",
            occupants
                .iter()
                .map(|o| format!("{} (PID {})", o.name, o.pid))
                .collect::<Vec<_>>()
                .join("、")
        ));
    }

    let ts = timestamp_string();
    let logs_root = data_dir().join("logs");
    let mut log_dir_path = logs_root.join(&ts);
    let mut suffix = 2;
    while log_dir_path.exists() {
        log_dir_path = logs_root.join(format!("{}-{}", ts, suffix));
        suffix += 1;
    }
    let backup_dir = log_dir_path.join("backups");
    fs::create_dir_all(&backup_dir).map_err(|e| format!("创建日志/备份目录失败: {}", e))?;
    let log_dir = path_to_string(&log_dir_path);
    append_log(&log_dir, "开始迁移");
    append_log(&log_dir, &format!("原位置: {}", old_path));
    append_log(&log_dir, &format!("新位置: {}", new_path));
    append_log(
        &log_dir,
        &format!(
            "文件夹大小: {}，文件 {}，子目录 {}，跨盘: {}",
            format_size(stats.bytes),
            stats.files,
            stats.dirs,
            if cross { "是" } else { "否" }
        ),
    );

    let refs = scan_references(&old_path);
    let auto_refs: Vec<RefItem> = refs.iter().filter(|r| r.auto).cloned().collect();
    let manual_refs: Vec<RefItem> = refs.iter().filter(|r| !r.auto).cloned().collect();
    log_ref_list(&log_dir, "将尝试自动更新的引用:", &auto_refs);
    log_ref_list(&log_dir, "仅提示、不自动修改的引用:", &manual_refs);

    progress("正在备份将被修改的引用", 0, 0);
    let prep = prepare_backups(&old_path, &new_path, &auto_refs, &backup_dir)?;
    append_log(
        &log_dir,
        &format!(
            "备份完成: 文件备份 {} 个，注册表/环境变量备份 {} 个",
            prep.file_backups.len(),
            prep.registry_backups.len()
        ),
    );

    let mut warnings: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    let mut cross_copy_done = false;

    if cross {
        append_log(&log_dir, "跨盘迁移：开始复制到新位置并校验");
        if let Err(e) = copy_tree(
            Path::new(&old_path),
            Path::new(&new_path),
            progress,
            stats.bytes,
        ) {
            let _ = fs::remove_dir_all(&new_path);
            restore_file_backups(&prep.file_backups);
            append_log(&log_dir, &format!("复制失败，已清理目标并回滚备份: {}", e));
            return Err(e);
        }
        progress("正在校验复制结果（逐文件核对内容）", 0, 0);
        if let Err(e) = verify_copy(Path::new(&old_path), Path::new(&new_path), Some(progress)) {
            let _ = fs::remove_dir_all(&new_path);
            restore_file_backups(&prep.file_backups);
            append_log(
                &log_dir,
                &format!("复制校验失败，已清理目标并回滚备份: {}", e),
            );
            return Err(e);
        }
        cross_copy_done = true;
        append_log(&log_dir, "复制与校验通过");
    } else {
        append_log(&log_dir, "同盘迁移：重命名文件夹");
        if let Err(e) = fs::rename(&old_path, &new_path) {
            restore_file_backups(&prep.file_backups);
            append_log(&log_dir, &format!("重命名文件夹失败: {}", e));
            return Err(format!("移动文件夹失败: {}", e));
        }
    }

    // Update registry / shortcuts / env via PowerShell.
    if !prep.ps_actions.is_empty() {
        progress("正在更新快捷方式、注册表与环境变量", 0, 0);
        match apply_actions(&old_path, &new_path, &prep.ps_actions) {
            Ok(done) => {
                changed.extend(done);
                append_log(&log_dir, "快捷方式/注册表/环境变量更新完成");
            }
            Err(e) => {
                let msg = rollback_after_ref_failure(
                    &log_dir,
                    &old_path,
                    &new_path,
                    cross,
                    &prep,
                    "更新引用失败",
                    &e,
                );
                return Err(msg);
            }
        }
    }

    // Update text config files.
    for r in &prep.config_refs {
        progress("正在更新配置文件中的路径", 0, 0);
        match modify_config_file(&r.meta.path, &old_path, &new_path) {
            Ok(0) => {
                append_log(
                    &log_dir,
                    &format!(
                        "配置文件在扫描后内容已变化，未找到需要替换的完整路径，本次未修改: {}",
                        r.meta.path
                    ),
                );
            }
            Ok(cnt) => {
                changed.push(format!("配置文件: {}（{} 处）", r.meta.path, cnt));
                append_log(
                    &log_dir,
                    &format!("已修改配置文件 {}，{} 处", r.meta.path, cnt),
                );
            }
            Err(e) => {
                let msg = rollback_after_ref_failure(
                    &log_dir,
                    &old_path,
                    &new_path,
                    cross,
                    &prep,
                    "修改配置文件失败",
                    &e,
                );
                return Err(msg);
            }
        }
    }

    let mut source_cleanup_incomplete = false;
    if cross && cross_copy_done {
        append_log(
            &log_dir,
            "修改引用成功，开始删除原目录（跨盘复制模式的最后一步）",
        );
        progress("正在删除原目录", 0, 0);
        if let Err(e) = fs::remove_dir_all(&old_path) {
            source_cleanup_incomplete = true;
            let w = format!(
                "新位置已就绪，但原目录未能完全删除（可能有文件被占用）。请先关闭占用程序；如需回到原位置，可点击“撤销上次迁移”，程序会先确认原位置只剩重复副本再清理并移回。详细原因: {}",
                e
            );
            warnings.push(w.clone());
            append_log(&log_dir, &w);
        } else {
            append_log(&log_dir, "原目录已删除");
        }
    }

    let mut receipt = LastReceipt {
        timestamp: ts.clone(),
        old_path,
        new_path,
        cross_volume: cross,
        changed,
        manual_refs: manual_refs
            .iter()
            .map(|r| format!("[{}] {} | {}", r.kind, r.source, r.snippet))
            .collect(),
        file_backups: prep.file_backups.clone(),
        registry_backups: prep.registry_backups.clone(),
        log_dir: log_dir.clone(),
        warnings,
        undone: false,
        source_cleanup_incomplete,
    };
    if record_undo {
        // Push to the undo stack before overwriting last_receipt.json, otherwise the
        // legacy fallback in load_undo_stack() would import the fresh receipt as a duplicate.
        if let Err(e) = push_undo_group(std::slice::from_ref(&receipt)) {
            let w = format!(
                "迁移已完成，但撤销记录写入失败，本次可能无法一键撤销：{}",
                e
            );
            append_log(&log_dir, &w);
            receipt.warnings.push(w);
        }
        if let Err(e) = save_receipt(&receipt) {
            let w = format!(
                "迁移已完成，但撤销记录写入失败，本次可能无法一键撤销：{}",
                e
            );
            append_log(&log_dir, &w);
            receipt.warnings.push(w);
        }
    }
    let _ = fs::write(
        log_dir_path.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt).unwrap_or_default(),
    );
    append_log(&log_dir, "迁移完成");
    append_log(&log_dir, REFERENCE_UPDATE_NOTICE);
    Ok(receipt)
}

/// Executes several folder migrations into the same target parent, one after another.
/// Returns the receipts of folders that completed and, when it stopped early, the failing
/// folder and its error message. Progress is reported as an overall percentage.
pub fn execute_batch_with_progress(
    folders: &[String],
    target_parent: &str,
    progress: Option<ProgressSink>,
) -> (Vec<LastReceipt>, Option<(String, String)>) {
    let noop = |_: &str, _: u64, _: u64| {};
    let outer: ProgressSink = match &progress {
        Some(p) => *p,
        None => &noop,
    };
    let total_n = folders.len().max(1) as u64;
    let mut done: Vec<LastReceipt> = Vec::new();
    let mut failed: Option<(String, String)> = None;
    for (i, folder) in folders.iter().enumerate() {
        let idx = i as u64;
        let name = display_name(folder);
        outer(
            &format!("批量迁移 {}/{}：{}", idx + 1, total_n, name),
            idx * 100,
            total_n * 100,
        );
        let name_stage = name.clone();
        let stage_sink = move |stage: &str, d: u64, t: u64| {
            let pct = if t > 0 {
                (d as f64 * 100.0 / t as f64).clamp(0.0, 100.0) as u64
            } else {
                0
            };
            outer(
                &format!("批量迁移 {}/{}：{} · {}", idx + 1, total_n, name_stage, stage),
                idx * 100 + pct,
                total_n * 100,
            );
        };
        match execute_migration_core(folder, target_parent, Some(&stage_sink), false) {
            Ok(r) => {
                done.push(r);
                outer(
                    &format!("批量迁移 {}/{} 完成：{}", idx + 1, total_n, name),
                    (idx + 1) * 100,
                    total_n * 100,
                );
            }
            Err(e) => {
                failed = Some((folder.clone(), e));
                break;
            }
        }
    }
    let _ = push_undo_group(&done);
    (done, failed)
}

fn undo_receipt(r: &mut LastReceipt) -> Result<String, String> {
    if r.undone {
        return Err("上一次迁移已经撤销过了".into());
    }
    if !Path::new(&r.new_path).is_dir() {
        return Err(format!("新位置不存在，无法撤销: {}", r.new_path));
    }
    if Path::new(&r.old_path).exists() {
        if !r.source_cleanup_incomplete {
            return Err(format!(
                "原位置已存在同名文件/文件夹，无法自动撤销: {}",
                r.old_path
            ));
        }
        if !Path::new(&r.old_path).is_dir() {
            return Err(format!(
                "原位置残留路径不是文件夹，无法自动清理，请手动检查: {}",
                r.old_path
            ));
        }
        verify_old_remnants_are_duplicates(
            Path::new(&r.old_path),
            Path::new(&r.new_path),
        )
        .map_err(|e| {
            format!(
                "原位置有上次未删完的残留，但无法确认它们都是新位置的重复副本：{}。为避免误删，请先手动检查原位置。",
                e
            )
        })?;
        if let Err(e) = fs::remove_dir_all(&r.old_path) {
            return Err(format!(
                "原位置有上次未删完的残留，但自动清理失败（可能有文件被占用）：{}。请关闭占用程序后再点击“撤销上次迁移”。",
                e
            ));
        }
        append_log(&r.log_dir, "已清理原位置残留的重复副本，继续撤销");
    }
    if let Some(parent) = Path::new(&r.old_path).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("重建原父目录失败: {}", e))?;
    }
    let (usages, procs) = enumerate_file_handles()?;
    let occ = occupants_for_folder(&r.new_path, &usages, &procs);
    if !occ.is_empty() {
        return Err(format!(
            "新位置仍有程序占用，无法撤销：{}。请关闭后再试。",
            occ.iter()
                .map(|o| format!("{} (PID {})", o.name, o.pid))
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let cross = has_cross_volume(&r.old_path, &r.new_path);
    if cross {
        let stats = dir_stats(Path::new(&r.new_path))?;
        if let Some(free) = free_space_bytes(&r.old_path) {
            if free < stats.bytes.saturating_add(64 * 1024 * 1024) {
                return Err("原磁盘空间不足，无法撤销（移回原位置）".into());
            }
        }
        let noop_p = |_: &str, _: u64, _: u64| {};
        if let Err(e) = copy_tree(
            Path::new(&r.new_path),
            Path::new(&r.old_path),
            &noop_p,
            0,
        ) {
            let note = if fs::remove_dir_all(&r.old_path).is_err() {
                "；清理未完成的副本失败，请手动检查原位置"
            } else {
                ""
            };
            return Err(format!("撤销时复制回原位置失败：{}{}", e, note));
        }
        if let Err(e) = verify_copy(Path::new(&r.new_path), Path::new(&r.old_path), None) {
            let note = if fs::remove_dir_all(&r.old_path).is_err() {
                "；清理校验失败的副本失败，请手动检查原位置"
            } else {
                ""
            };
            return Err(format!("撤销时复制校验失败：{}{}", e, note));
        }
        fs::remove_dir_all(&r.new_path).map_err(|e| format!("移回后删除新目录失败: {}", e))?;
    } else {
        fs::rename(&r.new_path, &r.old_path)
            .map_err(|e| format!("无法把文件夹移回原位置: {}", e))?;
    }
    let mut errs = Vec::new();
    errs.extend(restore_file_backups(&r.file_backups));
    errs.extend(restore_registry_backups(&r.old_path, &r.registry_backups));
    if !errs.is_empty() {
        let _ = save_receipt(r);
        return Err(format!(
            "文件夹已移回，但部分引用恢复失败：{}",
            errs.join("；")
        ));
    }
    r.undone = true;
    save_receipt(r)?;
    // Keep the per-run log receipt in sync so the history list shows "已撤销".
    let log_receipt = Path::new(&r.log_dir).join("receipt.json");
    let _ = fs::write(&log_receipt, serde_json::to_vec_pretty(&*r).unwrap_or_default());
    append_log(&r.log_dir, "已执行一键撤销：文件夹与引用已恢复到迁移前");
    Ok(format!(
        "已撤销：{} 已回到原位置",
        display_name(&r.old_path)
    ))
}

/// Undoes the most recent operation (single migration or batch). Earlier operations stay on
/// the undo stack so the user can keep clicking "撤销上次迁移" to walk further back.
pub fn undo_last_migration() -> Result<String, String> {
    let mut stack = load_undo_stack();
    stack.retain(|g| g.receipts.iter().any(|r| !r.undone));
    if stack.is_empty() {
        let _ = save_undo_stack(&stack);
        return Err("没有可撤销的迁移记录".into());
    }
    let idx = stack.len() - 1;
    let mut items = stack[idx].receipts.clone();
    let pending_count = items.iter().filter(|r| !r.undone).count();
    let mut restored: Vec<String> = Vec::new();
    let mut failure: Option<(String, String)> = None;
    let mut last_ok: Option<String> = None;
    for i in (0..items.len()).rev() {
        if items[i].undone {
            continue;
        }
        match undo_receipt(&mut items[i]) {
            Ok(msg) => {
                last_ok = Some(msg);
                restored.push(display_name(&items[i].old_path));
                stack[idx].receipts = items.clone();
                let _ = save_undo_stack(&stack);
            }
            Err(e) => {
                failure = Some((display_name(&items[i].old_path), e));
                stack[idx].receipts = items.clone();
                let _ = save_undo_stack(&stack);
                break;
            }
        }
    }
    if items.iter().all(|r| r.undone) {
        stack.pop();
    }
    let _ = save_undo_stack(&stack);
    if let Some((name, err)) = failure {
        if restored.is_empty() {
            return Err(format!("撤销失败：{}：{}", name, err));
        }
        return Err(format!(
            "批量撤销中途停止：已还原 {} 个（{}），轮到 {} 时失败：{}。处理后可再次点击“撤销上次迁移”继续。",
            restored.len(),
            restored.join("、"),
            name,
            err
        ));
    }
    if pending_count == 0 || restored.is_empty() {
        return Ok("没有需要撤销的文件夹".into());
    }
    let more = stack
        .iter()
        .filter(|g| g.receipts.iter().any(|r| !r.undone))
        .count();
    let base_msg = if pending_count == 1 {
        last_ok.unwrap_or_else(|| format!("已撤销：{} 已回到原位置", restored[0]))
    } else {
        format!(
            "已撤销批量迁移的 {} 个文件夹，全部回到原位置：{}",
            restored.len(),
            restored.join("、")
        )
    };
    if more > 0 {
        Ok(format!(
            "{}（还有更早的 {} 次迁移可继续点击“撤销上次迁移”撤销）",
            base_msg, more
        ))
    } else {
        Ok(base_msg)
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn scratch(tag: &str) -> PathBuf {
        let base = PathBuf::from(format!(
            r"C:\Temp\fm_batch_test_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn batch_preview_flags_same_name_and_nested_selection() {
        let base = scratch("conflict");
        let parent = base.join("dst");
        fs::create_dir_all(&parent).unwrap();
        let a = base.join("x").join("Data");
        let b = base.join("y").join("Data");
        fs::create_dir_all(a.join("inner")).unwrap();
        fs::create_dir_all(&b).unwrap();
        let parent_s = path_to_string(&parent);
        let plans = preview_batch(
            &[path_to_string(&a), path_to_string(&b)],
            &parent_s,
            &[],
            &HashMap::new(),
        );
        assert!(plans
            .iter()
            .all(|p| !p.eligible_for_preview
                && p.structural_issues.iter().any(|s| s.contains("同名"))));
        let plans2 = preview_batch(
            &[
                path_to_string(&base.join("x")),
                path_to_string(&a.join("inner")),
            ],
            &parent_s,
            &[],
            &HashMap::new(),
        );
        assert!(plans2
            .iter()
            .any(|p| p.structural_issues.iter().any(|s| s.contains("包含关系"))));
        assert!(plans2.iter().any(|p| !p.eligible_for_preview));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn batch_migrate_then_undo_restores_all() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let base = scratch("run");
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        let root = base.join("src");
        let parent = base.join("dst");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&parent).unwrap();
        let mut folders = Vec::new();
        for i in 1..=2 {
            let d = root.join(format!("Folder{}", i));
            fs::create_dir_all(d.join("sub")).unwrap();
            fs::write(d.join("a.txt"), format!("hello {}", i)).unwrap();
            fs::write(d.join("sub").join("b.bin"), vec![i as u8; 2048]).unwrap();
            folders.push(path_to_string(&d));
        }
        let parent_s = path_to_string(&parent);
        let (usages, procs) = enumerate_file_handles().unwrap();
        let plans = preview_batch(&folders, &parent_s, &usages, &procs);
        assert_eq!(plans.len(), 2);
        assert!(plans
            .iter()
            .all(|p| p.eligible_for_preview && p.occupants.is_empty()));
        let (done, failed) = execute_batch_with_progress(&folders, &parent_s, None);
        assert!(failed.is_none());
        assert_eq!(done.len(), 2);
        for (i, f) in folders.iter().enumerate() {
            assert!(!Path::new(f).exists());
            let newp = parent.join(format!("Folder{}", i + 1));
            assert_eq!(
                fs::read_to_string(newp.join("a.txt")).unwrap(),
                format!("hello {}", i + 1)
            );
            assert_eq!(fs::read(newp.join("sub").join("b.bin")).unwrap().len(), 2048);
        }
        assert!(has_pending_undo());
        assert_eq!(latest_undo_group().len(), 2);
        assert_ne!(done[0].log_dir, done[1].log_dir, "each migrated folder needs its own log dir");
        let hist = list_history(10);
        assert_eq!(hist.iter().filter(|h| !h.undone).count(), 2);
        let msg = undo_last_migration().expect("batch undo");
        println!("{}", msg);
        for (i, f) in folders.iter().enumerate() {
            assert!(Path::new(f).is_dir(), "restored {}", f);
            assert_eq!(
                fs::read_to_string(Path::new(f).join("a.txt")).unwrap(),
                format!("hello {}", i + 1)
            );
            assert!(!parent.join(format!("Folder{}", i + 1)).exists());
        }
        assert!(!has_pending_undo());
        assert!(latest_undo_group().is_empty());
        let hist_after = list_history(10);
        assert_eq!(hist_after.len(), 2);
        assert!(hist_after.iter().all(|h| h.undone));
        let _ = fs::remove_dir_all(&base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }

    #[test]
    fn preview_warns_on_onedrive_and_blocks_system_target() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let base = PathBuf::from(format!(r"C:\Temp\fm_target_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        let src = base.join("src").join("Demo");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "hi").unwrap();
        let one = base.join("OneDrive");
        fs::create_dir_all(&one).unwrap();
        let p1 = preview_migration(
            &path_to_string(&src),
            &path_to_string(&one),
            &[],
            &HashMap::new(),
        );
        assert!(
            p1.warnings.iter().any(|w| w.contains("OneDrive")),
            "missing OneDrive warning: {:?}",
            p1.warnings
        );
        assert!(p1.eligible_for_preview);
        let p2 = preview_migration(
            &path_to_string(&src),
            r"C:\Windows\Temp",
            &[],
            &HashMap::new(),
        );
        assert!(!p2.eligible_for_preview);
        assert!(
            p2.structural_issues
                .iter()
                .any(|s| s.contains("系统关键目录")),
            "missing system dir block: {:?}",
            p2.structural_issues
        );
        let _ = fs::remove_dir_all(&base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }

    #[test]
    #[ignore = "creates read-only config and temporary Desktop shortcuts (cleaned afterwards)"]
    fn real_readonly_config_and_shortcut_are_marked_manual() {
        use std::process::Command;
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let old_appdata = std::env::var_os("APPDATA");
        let pid = std::process::id();
        let base = PathBuf::from(format!(r"C:\Temp\fm_unwritable_test_{}", pid));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("源文件夹");
        let appdata = base.join("appdata");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::write(src.join("a.txt"), "data").unwrap();
        let src_s = path_to_string(&src);
        let cfg_dir = appdata.join("FolderMigrationAssistant_Readonly_Test9");
        fs::create_dir_all(&cfg_dir).unwrap();
        let rw_cfg = cfg_dir.join("writable.ini");
        let ro_cfg = cfg_dir.join("readonly.ini");
        fs::write(&rw_cfg, format!("dir={}\\rw\n", src_s)).unwrap();
        fs::write(&ro_cfg, format!("dir={}\\ro\n", src_s)).unwrap();
        let mut perm = fs::metadata(&ro_cfg).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&ro_cfg, perm).unwrap();
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        std::env::set_var("APPDATA", &appdata);

        let ps = |script: &str| {
            let out = Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "powershell failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let desktop = std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Desktop"))
            .unwrap();
        let rw_lnk = desktop.join(format!("FMA9_RW_{}.lnk", pid));
        let ro_lnk = desktop.join(format!("FMA9_RO_{}.lnk", pid));
        let sib_lnk = desktop.join(format!("FMA9_SIB_{}.lnk", pid));
        ps(&format!(
            "$ws=New-Object -ComObject WScript.Shell; foreach($pair in @(@('{rw}','RW'),@('{ro}','RO'))) {{ $lnk=$pair[0]; $sc=$ws.CreateShortcut($lnk); $sc.TargetPath='cmd.exe'; $sc.Arguments='/c echo {src}\\lnk'; $sc.WorkingDirectory='{src}'; $sc.Save() }}; Set-ItemProperty -LiteralPath '{ro}' -Name IsReadOnly -Value $true",
            rw = path_to_string(&rw_lnk),
            ro = path_to_string(&ro_lnk),
            src = src_s
        ));
        ps(&format!(
            "$ws=New-Object -ComObject WScript.Shell; $sc=$ws.CreateShortcut('{}'); $sc.TargetPath='cmd.exe'; $sc.Arguments='/c echo {}2\\lnk'; $sc.WorkingDirectory='{}2'; $sc.Save()",
            path_to_string(&sib_lnk),
            src_s,
            src_s
        ));
        let pin_dir = appdata.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
        fs::create_dir_all(&pin_dir).unwrap();
        let pin_lnk = pin_dir.join(format!("FMA9_PIN_{}.lnk", pid));
        ps(&format!(
            "$ws=New-Object -ComObject WScript.Shell; $sc=$ws.CreateShortcut('{}'); $sc.TargetPath='cmd.exe'; $sc.Arguments='/c echo {}\\pin'; $sc.WorkingDirectory='{}'; $sc.Save()",
            path_to_string(&pin_lnk),
            src_s,
            src_s
        ));
        let refs = scan_references(&src_s);
        let find = |needle: &str| {
            refs.iter().find(|r| {
                r.source.to_lowercase().contains(&needle.to_lowercase())
                    && (needle.ends_with(".ini") || needle.ends_with(".lnk"))
            })
        };
        let cfg_rw = find("writable.ini").expect("writable config not detected");
        let cfg_ro = find("readonly.ini").expect("readonly config not detected");
        let lnk_rw = find(&format!("FMA9_RW_{}.lnk", pid)).expect("writable shortcut not detected");
        let lnk_ro = find(&format!("FMA9_RO_{}.lnk", pid)).expect("readonly shortcut not detected");
        assert!(cfg_rw.auto, "writable config should be auto");
        assert!(!cfg_ro.auto, "readonly config should be manual");
        assert!(lnk_rw.auto, "writable shortcut should be auto: {:?}", lnk_rw);
        assert!(!lnk_ro.auto, "readonly shortcut should be manual: {:?}", lnk_ro);
        assert!(lnk_rw.kind == "快捷方式" && lnk_ro.kind == "快捷方式");
        assert!(
            find(&format!("FMA9_SIB_{}.lnk", pid)).is_none(),
            "sibling shortcut path with shared prefix must not be treated as a reference: {:?}",
            refs
        );
        let pin_ref = find(&format!("FMA9_PIN_{}.lnk", pid)).expect("taskbar pinned shortcut not detected");
        assert!(pin_ref.kind == "快捷方式" && pin_ref.auto, "taskbar pinned shortcut should be auto-fixable: {:?}", pin_ref);

        let moved_src = format!("{}_moved", src_s);
        let stale_done = apply_actions(
            &src_s,
            &moved_src,
            &[serde_json::json!({"type":"shortcut","path": path_to_string(&sib_lnk)})],
        )
        .expect("apply stale shortcut");
        assert!(
            stale_done.is_empty(),
            "unchanged shortcut must not be reported as changed: {:?}",
            stale_done
        );
        let read_lnk = |p: &Path| {
            let out = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "$ws=New-Object -ComObject WScript.Shell; $sc=$ws.CreateShortcut('{}'); [string]$sc.Arguments + '|' + [string]$sc.WorkingDirectory",
                        path_to_string(p)
                    ),
                ])
                .output()
                .unwrap();
            assert!(out.status.success());
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(
            read_lnk(&sib_lnk),
            format!("/c echo {}2\\lnk|{}2", src_s, src_s),
            "stale shortcut content must stay untouched"
        );
        let changed_done = apply_actions(
            &src_s,
            &moved_src,
            &[serde_json::json!({"type":"shortcut","path": path_to_string(&rw_lnk)})],
        )
        .expect("apply changed shortcut");
        assert_eq!(changed_done, vec![path_to_string(&rw_lnk)]);
        assert_eq!(
            read_lnk(&rw_lnk),
            format!("/c echo {}\\lnk|{}", moved_src, moved_src),
            "shortcut containing the old path should be updated"
        );

        for p in [&ro_cfg, &ro_lnk] {
            if p.exists() {
                let mut perm = fs::metadata(p).unwrap().permissions();
                perm.set_readonly(false);
                let _ = fs::set_permissions(p, perm);
            }
        }
        let _ = fs::remove_file(&rw_lnk);
        let _ = fs::remove_file(&ro_lnk);
        let _ = fs::remove_file(&sib_lnk);
        let _ = fs::remove_dir_all(&base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
        match old_appdata {
            Some(v) => std::env::set_var("APPDATA", v),
            None => std::env::remove_var("APPDATA"),
        }
    }

    #[test]
    #[ignore = "uses real installed-software scan and real OneDrive folder on this PC (read-only)"]
    fn real_target_safety_blocks_installed_software_and_warns_real_onedrive() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let base = PathBuf::from(format!(r"C:\Temp\fm_real_target_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        let src = base.join("src").join("Demo");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "hi").unwrap();
        let sw = crate::software::all();
        let installed = sw.iter().find(|s| {
            if !s.installed || !Path::new(&s.dir).is_dir() {
                return false;
            }
            let low = s.dir.to_lowercase();
            !low.starts_with(r"c:\program files")
                && !low.starts_with(r"c:\windows")
                && !low.starts_with(r"c:\programdata")
                && !low.starts_with(r"c:\users\pinsiyan\appdata")
        });
        if let Some(sw) = installed {
            println!("checking installed software target block: {} @ {}", sw.name, sw.dir);
            let block = crate::util::target_parent_block_reason(&sw.dir);
            assert!(
                block.as_deref().unwrap_or("").contains("已安装软件目录"),
                "installed dir should block target: {} -> {:?}",
                sw.dir,
                block
            );
            assert_eq!(crate::util::risk_info(&sw.dir).0, 2);
        } else {
            println!("no non-system installed software found; skipped installed-dir block check");
        }
        let one = PathBuf::from(r"C:\Users\Pinsiyan\OneDrive");
        if one.is_dir() {
            let p = preview_migration(
                &path_to_string(&src),
                &path_to_string(&one),
                &[],
                &HashMap::new(),
            );
            assert!(p.warnings.iter().any(|w| w.contains("OneDrive")));
            assert!(p.eligible_for_preview);
        }
        let _ = fs::remove_dir_all(&base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }

    #[test]
    #[ignore = "requires real HKCU registry/env and creates a temporary scheduled task"]
    fn real_reference_roundtrip_updates_and_undoes_registry_env_config_task() {
        use std::process::Command;
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let old_appdata = std::env::var_os("APPDATA");
        let pid = std::process::id();
        let base = PathBuf::from(format!(r"D:\_fm_ref_test_{}", pid));
        let dst_base = PathBuf::from(format!(r"C:\Temp\fm_ref_dst_{}", pid));
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&dst_base);
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&dst_base).unwrap();
        let src = base.join("源文件夹");
        let dst_parent = dst_base.join("目标");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst_parent).unwrap();
        fs::write(src.join("data.txt"), "hello refs").unwrap();
        let src_s = path_to_string(&src);
        let new_s = path_to_string(&dst_parent.join("源文件夹"));
        let appdata = base.join("appdata");
        fs::create_dir_all(&appdata).unwrap();
        let cfg_dir = appdata.join("FolderMigrationAssistant_Test9");
        fs::create_dir_all(&cfg_dir).unwrap();
        let cfg = cfg_dir.join("settings.ini");
        fs::write(&cfg, format!("dir={}\\cfg\n", src_s)).unwrap();
        let decoy = cfg_dir.join("sibling.ini");
        fs::write(&decoy, format!("dir={}2\\cfg\n", src_s)).unwrap();

        std::env::set_var("LOCALAPPDATA", base.join("local"));
        std::env::set_var("APPDATA", &appdata);
        let env_name = format!("FMA_TEST9_ENV_{}", pid);
        let env_sib = format!("{}_SIB", env_name);
        let task_name = format!("FolderMigrationAssistant_Test9_{}", pid);
        let task_sib = format!("{}_SIB", task_name);
        let ps = |script: &str| {
            let out = Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "powershell failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let reg_path = format!(r"HKCU:\Software\FolderMigrationAssistant_Test9_{}", pid);
        ps(&format!(
            "New-Item -Path '{}' -Force | Out-Null; New-ItemProperty -Path '{}' -Name 'TestPath' -Value '{}\\app' -PropertyType String -Force | Out-Null; New-ItemProperty -Path '{}' -Name 'TestPathSibling' -Value '{}2\\app' -PropertyType String -Force | Out-Null",
            reg_path, reg_path, src_s, reg_path, src_s
        ));
        ps(&format!(
            "$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment',$true); $k.SetValue('{}', '{}\\data', [Microsoft.Win32.RegistryValueKind]::ExpandString); $k.SetValue('{}', '{}2\\data', [Microsoft.Win32.RegistryValueKind]::String); $k.Close()",
            env_name, src_s, env_sib, src_s
        ));
        let _ = Command::new("schtasks.exe")
            .args([
                "/Create",
                "/TN",
                &task_name,
                "/TR",
                &format!("cmd.exe /c echo {}", src_s),
                "/SC",
                "ONCE",
                "/ST",
                "23:59",
                "/F",
            ])
            .output()
            .unwrap();
        let _ = Command::new("schtasks.exe")
            .args([
                "/Create",
                "/TN",
                &task_sib,
                "/TR",
                &format!("cmd.exe /c echo {}2\\sib", src_s),
                "/SC",
                "ONCE",
                "/ST",
                "23:58",
                "/F",
            ])
            .output()
            .unwrap();

        let refs = scan_references(&src_s);
        assert!(
            refs.iter().any(|r| r.kind == "注册表"
                && r.meta.value_name == "TestPath"
                && r.source.contains(&format!("FolderMigrationAssistant_Test9_{}", pid))),
            "registry ref not found: {:?}",
            refs
        );
        assert!(
            !refs
                .iter()
                .any(|r| r.meta.value_name == "TestPathSibling"),
            "sibling registry path with shared prefix must not be treated as a reference: {:?}",
            refs
        );
        assert!(
            refs.iter().any(|r| r.kind == "环境变量"
                && r.meta.rtype == "env"
                && r.meta.scope == "User"
                && r.meta.name == env_name
                && r.meta.value_kind == "ExpandString"
                && r.source.contains(&env_name)
                && r.auto),
            "env ref not found or misclassified: {:?}",
            refs
        );
        assert!(
            !refs.iter().any(|r| r.meta.rtype == "env" && r.meta.name == env_sib),
            "sibling env path with shared prefix must not be treated as a reference: {:?}",
            refs
        );
        assert!(
            refs.iter().any(|r| r.kind == "配置文件"
                && r.source.eq_ignore_ascii_case(&path_to_string(&cfg))),
            "config ref not found: {:?}",
            refs
        );
        assert!(
            !refs
                .iter()
                .any(|r| r.source.eq_ignore_ascii_case(&path_to_string(&decoy))),
            "sibling path with shared prefix must not be treated as a reference: {:?}",
            refs
        );
        assert!(
            refs.iter().any(|r| r.kind == "计划任务"
                && r.source.trim_start_matches('\\') == task_name
                && !r.auto),
            "task ref not found: {:?}",
            refs
        );
        assert!(
            !refs
                .iter()
                .any(|r| r.kind == "计划任务" && r.source.contains(&task_sib)),
            "sibling task path with shared prefix must not be treated as a reference: {:?}",
            refs
        );
        let plan = preview_migration(&src_s, &path_to_string(&dst_parent), &[], &HashMap::new());
        assert!(
            plan.eligible_for_preview,
            "preview issues: {:?}",
            plan.structural_issues
        );
        assert!(plan.manual_refs.iter().any(|r| r.kind == "计划任务"));

        let receipt =
            execute_migration_with_progress(&src_s, &path_to_string(&dst_parent), None)
                .expect("migration");
        assert!(
            receipt
                .changed
                .iter()
                .any(|c| c.contains(&format!("环境变量(User) {}", env_name))),
            "env branch was not used: {:?}",
            receipt.changed
        );
        assert!(!Path::new(&src_s).exists());
        assert!(Path::new(&new_s).is_dir());
        let reg_now = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-ItemProperty -Path '{}').TestPath", reg_path),
            ])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&reg_now.stdout).trim(),
            format!("{}\\app", new_s)
        );
        let env_now = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment'); $k.GetValueKind('{}').ToString() + '|' + $k.GetValue('{}', $null, 'DoNotExpandEnvironmentNames'); $k.Close()",
                    env_name, env_name
                ),
            ])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&env_now.stdout).trim(),
            format!("ExpandString|{}\\data", new_s)
        );
        assert_eq!(
            fs::read_to_string(&cfg).unwrap(),
            format!("dir={}\\cfg\n", new_s)
        );
        let task_xml = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "$s=New-Object -ComObject Schedule.Service; $s.Connect(); $s.GetFolder('\\').GetTask('{}').Xml",
                    task_name
                ),
            ])
            .output()
            .unwrap();
        let task_xml = String::from_utf8_lossy(&task_xml.stdout);
        assert!(task_xml.contains(&src_s), "manual task should remain pointed at old path");

        undo_last_migration().expect("undo");
        assert!(Path::new(&src_s).is_dir());
        assert!(!Path::new(&new_s).exists());
        let reg_back = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-ItemProperty -Path '{}').TestPath", reg_path),
            ])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&reg_back.stdout).trim(),
            format!("{}\\app", src_s)
        );
        let env_back = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment'); $k.GetValueKind('{}').ToString() + '|' + $k.GetValue('{}', $null, 'DoNotExpandEnvironmentNames'); $k.Close()",
                    env_name, env_name
                ),
            ])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&env_back.stdout).trim(),
            format!("ExpandString|{}\\data", src_s)
        );
        assert_eq!(
            fs::read_to_string(&cfg).unwrap(),
            format!("dir={}\\cfg\n", src_s)
        );

        let _ = Command::new("schtasks.exe")
            .args(["/Delete", "/TN", &task_name, "/F"])
            .output();
        let _ = Command::new("schtasks.exe")
            .args(["/Delete", "/TN", &task_sib, "/F"])
            .output();
        ps(&format!("Remove-Item -Path '{}' -Recurse -Force -ErrorAction SilentlyContinue", reg_path));
        ps(&format!(
            "[Environment]::SetEnvironmentVariable('{}', $null, 'User'); [Environment]::SetEnvironmentVariable('{}', $null, 'User')",
            env_name, env_sib
        ));
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&dst_base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
        match old_appdata {
            Some(v) => std::env::set_var("APPDATA", v),
            None => std::env::remove_var("APPDATA"),
        }
    }

    #[test]
    #[ignore = "migrates isolated UTF-16LE and GBK config folders between D: and C: (cleaned afterwards)"]
    fn real_utf16_and_gbk_configs_migrate_and_undo() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let old_appdata = std::env::var_os("APPDATA");
        let pid = std::process::id();
        let base = PathBuf::from(format!(r"D:\_fm_utf16_test_{}", pid));
        let dst_base = PathBuf::from(format!(r"C:\Temp\fm_utf16_dst_{}", pid));
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&dst_base);
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&dst_base).unwrap();
        let src = base.join("编码源");
        let dst_parent = dst_base.join("目标");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst_parent).unwrap();
        fs::write(src.join("data.txt"), "utf16 config test").unwrap();
        let src_s = path_to_string(&src);
        let new_s = path_to_string(&dst_parent.join("编码源"));
        let appdata = base.join("appdata");
        let cfg_dir = appdata.join("FmaUtf16Test");
        fs::create_dir_all(&cfg_dir).unwrap();
        let cfg = cfg_dir.join("settings.ini");
        let original = format!("[Paths]\r\nDataDir={}\\data\r\n", src_s);
        let encoding = crate::util::TextEncoding::Utf16Le;
        fs::write(&cfg, crate::util::encode_text(encoding, &original).unwrap()).unwrap();
        let gbk_cfg = cfg_dir.join("legacy_gbk.ini");
        let gbk_original = format!("[路径]\r\n数据目录={}\\数据\r\n", src_s);
        fs::write(
            &gbk_cfg,
            crate::util::encode_text(crate::util::TextEncoding::Gbk, &gbk_original).unwrap(),
        )
        .unwrap();
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        std::env::set_var("APPDATA", &appdata);

        let refs = scan_references(&src_s);
        assert!(
            refs.iter().any(|r| r.kind == "配置文件"
                && r.source.eq_ignore_ascii_case(&path_to_string(&cfg))
                && r.auto),
            "utf16 config ref not found: {:?}",
            refs
        );
        assert!(
            refs.iter().any(|r| r.kind == "配置文件"
                && r.source.eq_ignore_ascii_case(&path_to_string(&gbk_cfg))
                && r.auto),
            "gbk config ref not found: {:?}",
            refs
        );
        let plan = preview_migration(&src_s, &path_to_string(&dst_parent), &[], &HashMap::new());
        assert!(plan.eligible_for_preview, "preview issues: {:?}", plan.structural_issues);
        execute_migration_with_progress(&src_s, &path_to_string(&dst_parent), None)
            .expect("migration");
        assert!(!src.exists() && Path::new(&new_s).is_dir());
        let after = fs::read(&cfg).unwrap();
        assert_eq!(&after[..2], &[0xFF, 0xFE]);
        let (enc_after, text_after) = crate::util::decode_text(&after).unwrap();
        assert_eq!(enc_after, encoding);
        assert_eq!(text_after, format!("[Paths]\r\nDataDir={}\\data\r\n", new_s));
        let gbk_after = fs::read(&gbk_cfg).unwrap();
        let (gbk_enc_after, gbk_text_after) = crate::util::decode_text(&gbk_after).unwrap();
        assert_eq!(gbk_enc_after, crate::util::TextEncoding::Gbk);
        assert_eq!(gbk_text_after, format!("[路径]\r\n数据目录={}\\数据\r\n", new_s));

        undo_last_migration().expect("undo");
        assert!(src.is_dir() && !Path::new(&new_s).exists());
        let back = fs::read(&cfg).unwrap();
        assert_eq!(&back[..2], &[0xFF, 0xFE]);
        let (enc_back, text_back) = crate::util::decode_text(&back).unwrap();
        assert_eq!(enc_back, encoding);
        assert_eq!(text_back, original);
        let gbk_back = fs::read(&gbk_cfg).unwrap();
        let (gbk_enc_back, gbk_text_back) = crate::util::decode_text(&gbk_back).unwrap();
        assert_eq!(gbk_enc_back, crate::util::TextEncoding::Gbk);
        assert_eq!(gbk_text_back, gbk_original);

        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&dst_base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
        match old_appdata {
            Some(v) => std::env::set_var("APPDATA", v),
            None => std::env::remove_var("APPDATA"),
        }
    }

    #[test]
    fn verify_copy_rejects_same_size_different_content_and_missing_empty_dir() {
        let root = scratch("verify_content");
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("empty")).unwrap();
        fs::create_dir_all(dst.join("empty")).unwrap();
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(dst.join("sub")).unwrap();
        fs::write(src.join("sub").join("a.bin"), b"abcd").unwrap();
        fs::write(dst.join("sub").join("a.bin"), b"abcd").unwrap();
        assert!(verify_copy(&src, &dst, None).is_ok());

        fs::write(dst.join("sub").join("a.bin"), b"abXd").unwrap();
        let err = verify_copy(&src, &dst, None).expect_err("same-size corruption must fail");
        assert!(err.contains("文件内容不一致"), "unexpected error: {}", err);

        fs::write(dst.join("sub").join("a.bin"), b"abcd").unwrap();
        fs::remove_dir(dst.join("empty")).unwrap();
        let err = verify_copy(&src, &dst, None).expect_err("missing empty dir must fail");
        assert!(err.contains("目标缺少文件夹"), "unexpected error: {}", err);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_cleans_partial_old_remnants_only_when_they_are_duplicate_copies() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let base = scratch("partial_remnant");
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        let old = base.join("original").join("Data");
        let new = base.join("moved").join("Data");
        fs::create_dir_all(old.join("sub")).unwrap();
        fs::create_dir_all(new.join("sub")).unwrap();
        fs::write(old.join("sub").join("keep.txt"), "same content").unwrap();
        fs::write(new.join("sub").join("keep.txt"), "same content").unwrap();
        fs::write(new.join("only_new.txt"), "complete copy").unwrap();
        let log_dir = base.join("log");
        fs::create_dir_all(&log_dir).unwrap();
        let mut r = LastReceipt {
            timestamp: "test".into(),
            old_path: path_to_string(&old),
            new_path: path_to_string(&new),
            cross_volume: true,
            log_dir: path_to_string(&log_dir),
            source_cleanup_incomplete: true,
            ..Default::default()
        };

        // A newly added file in the old location must never be deleted automatically.
        fs::write(old.join("user_added.txt"), "do not delete").unwrap();
        let err = undo_receipt(&mut r).expect_err("extra leftover file must block undo");
        assert!(err.contains("新位置没有的文件"), "unexpected error: {}", err);
        assert!(old.join("user_added.txt").exists());
        assert!(new.exists());
        assert!(!r.undone);

        // Once the old location contains only identical duplicates, undo may clean it and move back.
        fs::remove_file(old.join("user_added.txt")).unwrap();
        let msg = undo_receipt(&mut r).expect("undo should clean identical remnants");
        assert!(msg.contains("已撤销"), "unexpected message: {}", msg);
        assert!(r.undone);
        assert!(!new.exists());
        assert_eq!(
            fs::read_to_string(old.join("sub").join("keep.txt")).unwrap(),
            "same content"
        );
        assert_eq!(fs::read_to_string(old.join("only_new.txt")).unwrap(), "complete copy");
        let _ = fs::remove_dir_all(&base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }

    #[test]
    #[ignore = "copies a folder back from C: to D: after partial old remnants (cleaned afterwards)"]
    fn real_undo_recovers_from_partial_old_remnants_across_drives() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let pid = std::process::id();
        let old_root = PathBuf::from(format!(r"D:\_fm_partial_test_{}", pid));
        let new_root = PathBuf::from(format!(r"C:\Temp\fm_partial_dst_{}", pid));
        let _ = fs::remove_dir_all(&old_root);
        let _ = fs::remove_dir_all(&new_root);
        let old = old_root.join("original").join("Data");
        let new = new_root.join("moved").join("Data");
        fs::create_dir_all(old.join("sub")).unwrap();
        fs::create_dir_all(new.join("sub")).unwrap();
        fs::write(old.join("sub").join("keep.txt"), "same content").unwrap();
        fs::write(new.join("sub").join("keep.txt"), "same content").unwrap();
        fs::write(new.join("only_new.txt"), "complete copy").unwrap();
        let log_dir = new_root.join("log");
        fs::create_dir_all(&log_dir).unwrap();
        std::env::set_var("LOCALAPPDATA", new_root.join("local"));
        let mut r = LastReceipt {
            timestamp: "test".into(),
            old_path: path_to_string(&old),
            new_path: path_to_string(&new),
            cross_volume: true,
            log_dir: path_to_string(&log_dir),
            source_cleanup_incomplete: true,
            ..Default::default()
        };
        fs::write(old.join("user_added.txt"), "keep me").unwrap();
        let err = undo_receipt(&mut r).expect_err("extra leftover file must block undo");
        assert!(err.contains("新位置没有的文件"), "unexpected error: {}", err);
        assert!(old.join("user_added.txt").exists());
        fs::remove_file(old.join("user_added.txt")).unwrap();

        let msg = undo_receipt(&mut r).expect("cross-drive undo should recover");
        assert!(msg.contains("已撤销"), "unexpected message: {}", msg);
        assert!(r.undone);
        assert!(!new.exists());
        assert_eq!(
            fs::read_to_string(old.join("sub").join("keep.txt")).unwrap(),
            "same content"
        );
        assert_eq!(fs::read_to_string(old.join("only_new.txt")).unwrap(), "complete copy");
        let _ = fs::remove_dir_all(&old_root);
        let _ = fs::remove_dir_all(&new_root);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }

    #[test]
    fn undo_stack_walks_back_multiple_migrations_in_reverse_order() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_local = std::env::var_os("LOCALAPPDATA");
        let base = scratch("stack");
        std::env::set_var("LOCALAPPDATA", base.join("local"));
        let root = base.join("src");
        let parent = base.join("dst");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&parent).unwrap();
        let mut folders = Vec::new();
        for i in 1..=2 {
            let d = root.join(format!("Folder{}", i));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("note.txt"), format!("data {}", i)).unwrap();
            folders.push(path_to_string(&d));
        }
        let parent_s = path_to_string(&parent);
        for f in &folders {
            execute_migration_with_progress(f, &parent_s, None).expect("single migration");
        }
        assert!(has_pending_undo());
        // Undo the latest (Folder2) first; Folder1 must remain pending.
        let msg1 = undo_last_migration().expect("undo 1");
        println!("{}", msg1);
        assert!(Path::new(&folders[0]).exists() == false);
        assert!(Path::new(&folders[1]).is_dir());
        assert!(!parent.join("Folder2").exists());
        assert!(parent.join("Folder1").is_dir());
        assert!(has_pending_undo());
        assert!(msg1.contains("还有更早的"));
        let msg2 = undo_last_migration().expect("undo 2");
        println!("{}", msg2);
        assert!(Path::new(&folders[0]).is_dir());
        assert!(!parent.join("Folder1").exists());
        assert_eq!(fs::read_to_string(Path::new(&folders[0]).join("note.txt")).unwrap(), "data 1");
        assert!(!has_pending_undo());
        assert!(undo_last_migration().is_err());
        let _ = fs::remove_dir_all(&base);
        match old_local {
            Some(v) => std::env::set_var("LOCALAPPDATA", v),
            None => std::env::remove_var("LOCALAPPDATA"),
        }
    }

    #[test]
    fn clear_all_user_data_removes_logs_backups_and_undo() {
        let base = scratch("clear_data");
        let dir = base.join("FolderMigrationAssistant");
        fs::create_dir_all(dir.join("logs").join("2026")).unwrap();
        fs::write(dir.join("logs").join("2026").join("receipt.json"), "{}").unwrap();
        fs::create_dir_all(dir.join("exports")).unwrap();
        fs::write(dir.join("exports").join("history.csv"), "x").unwrap();
        fs::write(dir.join("undo_stack.json"), "[]").unwrap();
        let report = clear_dir_contents(&dir).unwrap();
        assert_eq!(report.removed_entries, 3);
        assert!(report.failed_paths.is_empty());
        assert!(dir.is_dir());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn clear_data_clears_readonly_files_and_reports_blocked_ones() {
        let base = scratch("clear_readonly");
        let dir = base.join("FolderMigrationAssistant");
        fs::create_dir_all(dir.join("logs")).unwrap();
        let ro = dir.join("logs").join("readonly.txt");
        fs::write(&ro, "readonly").unwrap();
        let mut perms = fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro, perms).unwrap();

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let locked = dir.join("locked.txt");
            let handle = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .share_mode(0)
                .open(&locked)
                .unwrap();
            let report = clear_dir_contents(&dir).unwrap();
            assert!(!ro.exists(), "read-only file should be cleared");
            assert!(!dir.join("logs").exists());
            assert!(locked.exists());
            assert!(
                report.failed_paths.iter().any(|p| p.contains("locked.txt")),
                "blocked file should be reported: {:?}",
                report.failed_paths
            );
            assert_eq!(report.removed_entries, 1);
            drop(handle);
        }
        #[cfg(not(windows))]
        {
            let report = clear_dir_contents(&dir).unwrap();
            assert!(report.failed_paths.is_empty());
            assert!(!ro.exists());
            assert_eq!(report.removed_entries, 1);
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_hidden_item_restores_only_that_record() {
        let base = scratch("restore_one");
        let logs = base.join("logs");
        let first = logs.join("first");
        let second = logs.join("second");
        for dir in [&first, &second] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("receipt.json"), "{}").unwrap();
            fs::write(dir.join("hidden.txt"), "removed").unwrap();
        }
        let first_s = first.to_string_lossy().to_string();
        assert!(restore_hidden_item(&first_s).unwrap());
        assert!(!first.join("hidden.txt").exists());
        assert!(second.join("hidden.txt").exists());
        assert_eq!(hidden_history_count_in(&logs), 1);
        assert!(!restore_hidden_item(&first_s).unwrap());
        let no_receipt = logs.join("not-a-record");
        fs::create_dir_all(&no_receipt).unwrap();
        assert!(restore_hidden_item(&no_receipt.to_string_lossy()).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_hidden_history_restores_marked_records_only() {
        let base = scratch("restore_hidden");
        let logs = base.join("logs");
        let hidden = logs.join("hidden-log");
        fs::create_dir_all(&hidden).unwrap();
        fs::write(hidden.join("receipt.json"), "{}").unwrap();
        fs::write(hidden.join("hidden.txt"), "removed").unwrap();
        let visible = logs.join("visible-log");
        fs::create_dir_all(&visible).unwrap();
        fs::write(visible.join("receipt.json"), "{}").unwrap();
        let no_receipt = logs.join("not-a-record");
        fs::create_dir_all(&no_receipt).unwrap();
        fs::write(no_receipt.join("hidden.txt"), "removed").unwrap();

        assert_eq!(hidden_history_count_in(&logs), 1);
        assert_eq!(restore_hidden_history_in(&logs).unwrap(), 1);
        assert!(!hidden.join("hidden.txt").exists());
        assert!(!visible.join("hidden.txt").exists());
        assert!(no_receipt.join("hidden.txt").exists());
        assert_eq!(hidden_history_count_in(&logs), 0);
        let _ = fs::remove_dir_all(&base);
    }
}
