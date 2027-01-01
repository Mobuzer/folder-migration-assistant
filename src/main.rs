#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod handles;
mod migrate;
mod refs;
mod single_instance;
mod software;
mod update;
mod util;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slint::{Model, ModelRc, VecModel};

use handles::{
    enumerate_file_handles, occupants_for_folder, occupied_folders_on_drive, OccupantInfo,
};
use migrate::{
    clear_all_user_data, execute_batch_with_progress, execute_migration_with_progress,
    has_pending_undo, hidden_history_count, hide_all_history, hide_history_item,
    latest_undo_group, list_history, preview_batch, preview_migration, repair_references,
    report_file, restore_hidden_history, restore_hidden_item, undo_last_migration, MigrationPlan,
    REFERENCE_UPDATE_NOTICE,
};
use refs::{choose_folder_dialog, scan_references, RefItem};
use software::{SoftwareInfo, SoftwareUse as SwUse};
use util::{
    clean_path_string, copy_to_clipboard, data_dir, dir_stats, disk_space_bytes, display_name,
    drive_letter, format_size, free_space_bytes, list_drives, path_to_string, reveal_in_explorer,
    risk_info, same_path,
};

slint::include_modules!();

#[derive(Clone)]
struct RowData {
    path: String,
    name: String,
    size_text: String,
    status_text: String,
    badge: String,
    badge_kind: i32,
    occupied: bool,
    checked: bool,
}

impl RowData {
    fn into_row(self) -> FolderRow {
        FolderRow {
            path: self.path.into(),
            name: self.name.into(),
            size_text: self.size_text.into(),
            status_text: self.status_text.into(),
            badge: self.badge.into(),
            badge_kind: self.badge_kind,
            occupied: self.occupied,
            checked: self.checked,
        }
    }
}

#[derive(Clone)]
struct DetailData {
    path: String,
    name: String,
    size_text: String,
    size_bytes: Option<u64>,
    risk_title: String,
    risk_note: String,
    risk_kind: i32,
    occupants: Vec<OccupantInfo>,
    references: Vec<RefItem>,
    software: Vec<SwUse>,
    software_total: usize,
    can_migrate: bool,
}

thread_local! {
    static STATE: RefCell<Option<Rc<AppState>>> = RefCell::new(None);
}

fn current_state() -> Rc<AppState> {
    STATE.with(|s| s.borrow().as_ref().cloned().expect("app state"))
}

fn drive_chip_from_space(label: &str, space: Option<(u64, u64)>, selected: bool) -> DriveChip {
    let (free, total) = match space {
        Some((f, t)) if t > 0 => (f.min(t), t),
        _ => (0, 0),
    };
    let free_text = if total > 0 {
        format!("余 {}", format_size(free))
    } else {
        "容量未知".to_string()
    };
    let used_ratio = if total > 0 {
        (1.0 - (free as f64 / total as f64)).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    DriveChip {
        label: label.into(),
        free_text: free_text.into(),
        used_ratio,
        selected,
    }
}

fn drive_is_active(label: &str, active: &str) -> bool {
    match (drive_letter(label), drive_letter(active)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn drive_chips(active: &str) -> Vec<DriveChip> {
    list_drives()
        .into_iter()
        .map(|d| {
            let space = disk_space_bytes(&d);
            let selected = drive_is_active(&d, active);
            drive_chip_from_space(&d, space, selected)
        })
        .collect()
}

fn apply_drive_chips(ui: &AppWindow) {
    let active = ui.get_active_drive().to_string();
    ui.set_drives(ModelRc::from(Rc::new(VecModel::from(drive_chips(&active)))));
}

/// "After migration" text for a target-drive quick-pick card.
fn target_drive_after_text(st: &AppState, root: &str, free: u64) -> String {
    let root_letter = drive_letter(root);
    if st.batch_mode.get() {
        let sel = st.batch_selected.borrow().clone();
        if sel.is_empty() {
            return String::new();
        }
        let sizes = st.batch_sizes.borrow();
        let mut total: u64 = 0;
        let mut pending = false;
        let mut unknown = false;
        for p in &sel {
            match sizes.get(&size_key(p)) {
                Some(Some(b)) => total = total.saturating_add(*b),
                Some(None) => unknown = true,
                None => pending = true,
            }
        }
        if pending {
            return "迁移后余量计算中…".into();
        }
        if unknown {
            return "迁移后余量：大小未知".into();
        }
        if free < total {
            return "空间可能不够".into();
        }
        return format!("迁移后约余 {}", format_size(free.saturating_sub(total)));
    }
    let folder = st.current_folder.borrow().clone().unwrap_or_default();
    if folder.is_empty() {
        return String::new();
    }
    let same = match (drive_letter(&folder), root_letter) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
        _ => false,
    };
    if same {
        return "同盘移动，不额外占用".into();
    }
    let cached = st
        .batch_sizes
        .borrow()
        .get(&size_key(&folder))
        .cloned();
    match cached {
        Some(Some(bytes)) => {
            if free < bytes {
                "空间可能不够".into()
            } else {
                format!("迁移后约余 {}", format_size(free.saturating_sub(bytes)))
            }
        }
        Some(None) => "迁移后余量：大小未知".into(),
        None => "迁移后余量计算中…".into(),
    }
}

fn target_drive_rows(st: &AppState) -> Vec<TargetDrive> {
    let parent = st.ui.get_target_parent().to_string();
    let parent_letter = drive_letter(parent.trim());
    list_drives()
        .into_iter()
        .map(|d| {
            let space = disk_space_bytes(&d);
            let (free_text, after_text) = match space {
                Some((free, total)) if total > 0 => {
                    let after = target_drive_after_text(st, &d, free);
                    (format!("可用 {}", format_size(free)), after)
                }
                _ => ("容量未知".to_string(), String::new()),
            };
            let selected = match (parent_letter, drive_letter(&d)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
                _ => false,
            };
            TargetDrive {
                label: d.as_str().into(),
                kind_text: util::drive_kind_text(&d).into(),
                free_text: free_text.into(),
                after_text: after_text.into(),
                selected,
            }
        })
        .collect()
}

fn apply_target_drives(st: &AppState) {
    let rows = target_drive_rows(st);
    // Avoid replacing the model when nothing changed (e.g. while typing a target
    // path inside an existing drive): updating it during text editing makes the
    // input's live final-path preview miss later keystrokes.
    let current = st.ui.get_target_drives();
    let same = current.row_count() == rows.len()
        && rows.iter().enumerate().all(|(i, r)| {
            current
                .row_data(i)
                .map(|c| {
                    c.label == r.label
                        && c.kind_text == r.kind_text
                        && c.free_text == r.free_text
                        && c.after_text == r.after_text
                        && c.selected == r.selected
                })
                .unwrap_or(false)
        });
    if !same {
        st.ui
            .set_target_drives(ModelRc::from(Rc::new(VecModel::from(rows))));
    }
}

struct AppState {
    ui: Rc<AppWindow>,
    model: Rc<VecModel<FolderRow>>,
    /// Filtered copy of `model` that is shown in the left list.
    view_model: Rc<VecModel<FolderRow>>,
    folder_query: RefCell<String>,
    last_plan: RefCell<Option<MigrationPlan>>,
    last_batch: RefCell<Option<Vec<MigrationPlan>>>,
    batch_mode: Cell<bool>,
    batch_selected: RefCell<Vec<String>>,
    /// Folder size cache used by batch mode: lowercase path -> Some(bytes) or None when unreadable.
    batch_sizes: RefCell<HashMap<String, Option<u64>>>,
    batch_size_started: RefCell<HashSet<String>>,
    /// Queued paths waiting for the background list-size worker (at most 2 run at once).
    size_queue: RefCell<VecDeque<String>>,
    size_inflight: Cell<usize>,
    current_folder: RefCell<Option<String>>,
    pending_rescan: Cell<bool>,
    mig_timer: RefCell<Option<Rc<slint::Timer>>>,
    software_all: RefCell<Vec<SoftwareInfo>>,
    software_query: RefCell<String>,
    history_all: RefCell<Vec<migrate::HistoryItem>>,
    history_query: RefCell<String>,
    sort_mode: Cell<i32>,
    pending_update: RefCell<Option<update::UpdateInfo>>,
    copy_feedback_seq: Cell<u64>,
}

fn size_key(path: &str) -> String {
    clean_path_string(path).to_lowercase()
}

fn default_detail() -> Detail {
    Detail {
        path: "".into(),
        name: "".into(),
        size_text: "".into(),
        risk_title: "".into(),
        risk_note: "".into(),
        risk_kind: 0,
        occupants: ModelRc::new(VecModel::from(Vec::<Occupant>::new())),
        references: ModelRc::new(VecModel::from(Vec::<Reference>::new())),
        software: ModelRc::new(VecModel::from(Vec::<SoftwareUse>::new())),
        software_total: 0,
        can_migrate: false,
    }
}

fn row_badge(risk_level: i32) -> (String, i32) {
    if risk_level >= 2 {
        ("禁止迁移".to_string(), 2)
    } else if risk_level >= 1 {
        ("注意".to_string(), 1)
    } else {
        (String::new(), 0)
    }
}

fn default_rows() -> Vec<RowData> {
    let mut dirs: Vec<String> = Vec::new();
    let mut roots: Vec<String> = Vec::new();
    if let Ok(desktop) = std::env::var("USERPROFILE") {
        roots.push(format!(r"{}\Desktop", desktop));
    }
    roots.push(r"D:\".to_string());
    for root in roots {
        if let Ok(rd) = fs::read_dir(&root) {
            for e in rd.flatten() {
                if let Ok(ft) = e.file_type() {
                    if ft.is_dir() {
                        let name = e.file_name().to_string_lossy().to_string();
                        if name.starts_with('.')
                            || name.eq_ignore_ascii_case("desktop.ini")
                            || name.eq_ignore_ascii_case("$RECYCLE.BIN")
                            || name.eq_ignore_ascii_case("System Volume Information")
                            || name.eq_ignore_ascii_case("Recovery")
                        {
                            continue;
                        }
                        let p = path_to_string(&e.path());
                        if !dirs.iter().any(|d| same_path(d, &p)) {
                            dirs.push(p);
                        }
                    }
                }
            }
        }
    }
    dirs.sort_by(|a, b| {
        display_name(a)
            .to_lowercase()
            .cmp(&display_name(b).to_lowercase())
    });
    dirs.truncate(80);
    dirs.into_iter()
        .map(|p| {
            let (lvl, _, _) = risk_info(&p);
            let (badge, kind) = row_badge(lvl);
            RowData {
                name: display_name(&p),
                path: p,
                size_text: "大小 —".into(),
                status_text: String::new(),
                badge,
                badge_kind: kind,
                occupied: false,
                checked: false,
            }
        })
        .collect()
}

fn rows_from_occupied(
    folders: Vec<handles::OccupiedFolder>,
    procs: &std::collections::HashMap<u32, handles::ProcessInfo>,
) -> Vec<RowData> {
    folders
        .into_iter()
        .map(|f| {
            let mut names: Vec<String> = f
                .pids
                .iter()
                .map(|pid| {
                    procs
                        .get(pid)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| format!("PID {}", pid))
                })
                .collect();
            names.sort();
            names.dedup();
            let shown = if names.len() > 4 {
                format!("{} 等 {} 个程序", names[..4].join("、"), names.len())
            } else {
                names.join("、")
            };
            let (lvl, _, _) = risk_info(&f.path);
            let (badge, kind) = row_badge(lvl);
            RowData {
                name: display_name(&f.path),
                path: f.path,
                size_text: "大小 —".into(),
                status_text: format!(
                    "{} 个程序占用（{} 句柄）：{}",
                    f.pids.len(),
                    f.handle_count,
                    shown
                ),
                badge,
                badge_kind: kind,
                occupied: true,
                checked: false,
            }
        })
        .collect()
}

fn risk_counts(rows: &[RowData]) -> (usize, usize, usize) {
    let mut can = 0usize;
    let mut caution = 0usize;
    let mut blocked = 0usize;
    for r in rows {
        match r.badge_kind {
            2 => blocked += 1,
            1 => caution += 1,
            _ => can += 1,
        }
    }
    (can, caution, blocked)
}

fn detail_to_ui(d: DetailData) -> Detail {
    let occupants: Vec<Occupant> = d
        .occupants
        .into_iter()
        .map(|o| Occupant {
            name: o.name.into(),
            pid: o.pid.to_string().into(),
            exe: o.exe.into(),
            detail: o.detail.into(),
        })
        .collect();
    let references: Vec<Reference> = d
        .references
        .into_iter()
        .map(|r| Reference {
            kind: r.kind.into(),
            source: r.source.into(),
            snippet: r.snippet.into(),
            auto: r.auto,
        })
        .collect();
    let software: Vec<SoftwareUse> = d
        .software
        .into_iter()
        .map(|s| {
            let icon = load_software_icon(&s.icon);
            SoftwareUse {
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                initial: software_initial(&s.name).into(),
                name: s.name.into(),
                meta: s.meta.into(),
                dir: s.dir.into(),
                relation: s.relation.into(),
                tag: s.tag.into(),
                installed: s.installed,
            }
        })
        .collect();
    Detail {
        path: d.path.into(),
        name: d.name.into(),
        size_text: d.size_text.into(),
        risk_title: d.risk_title.into(),
        risk_note: d.risk_note.into(),
        risk_kind: d.risk_kind,
        occupants: ModelRc::new(VecModel::from(occupants)),
        references: ModelRc::new(VecModel::from(references)),
        software: ModelRc::new(VecModel::from(software)),
        software_total: d.software_total as i32,
        can_migrate: d.can_migrate,
    }
}

fn load_software_icon(icon_path: &str) -> Option<slint::Image> {
    if icon_path.is_empty() {
        return None;
    }
    slint::Image::load_from_path(Path::new(icon_path)).ok()
}

fn software_initial(name: &str) -> String {
    name.chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string())
}

fn software_rows_to_ui(list: &[SoftwareInfo]) -> Vec<SoftwareRow> {
    list.iter()
        .map(|s| {
            let icon = load_software_icon(&s.icon);
            SoftwareRow {
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                initial: software_initial(&s.name).into(),
                name: s.name.clone().into(),
                meta: software::meta_text(s).into(),
                dir: s.dir.clone().into(),
                source: s.source.clone().into(),
                installed: s.installed,
            }
        })
        .collect()
}

fn apply_software_filter(st: &Rc<AppState>, query: &str) {
    let all = st.software_all.borrow().clone();
    let shown = software::filter_by_query(&all, query);
    st.ui.set_software(ModelRc::new(VecModel::from(software_rows_to_ui(
        &shown,
    ))));
    st.ui.set_software_total(all.len() as i32);
}

fn folder_row_matches(row: &FolderRow, query: &str) -> bool {
    let words: Vec<String> = query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    if words.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {}",
        row.name, row.path, row.status_text, row.badge
    )
    .to_lowercase();
    words.iter().all(|w| hay.contains(w))
}

fn row_known_size(row: &FolderRow, sizes: &HashMap<String, Option<u64>>) -> Option<u64> {
    sizes
        .get(&size_key(&row.path))
        .cloned()
        .flatten()
}

/// Sorts visible rows in place. Mode 0 = name, 1 = known size (largest first,
/// unscanned last), 2 = risk (blocked first, then warning, then normal).
fn sort_folder_rows(
    rows: &mut [FolderRow],
    mode: i32,
    sizes: &HashMap<String, Option<u64>>,
) {
    let by_name = |a: &FolderRow, b: &FolderRow| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
    };
    match mode {
        1 => rows.sort_by(|a, b| {
            let sa = row_known_size(a, sizes);
            let sb = row_known_size(b, sizes);
            match (sa, sb) {
                (Some(x), Some(y)) => y.cmp(&x).then_with(|| by_name(a, b)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => by_name(a, b),
            }
        }),
        2 => rows.sort_by(|a, b| {
            b.badge_kind
                .cmp(&a.badge_kind)
                .then_with(|| by_name(a, b))
        }),
        _ => rows.sort_by(by_name),
    }
}

/// Returns whether a row passes the current search keyword and "only migratable" toggle.
fn folder_row_visible(row: &FolderRow, query: &str, only_migratable: bool) -> bool {
    (!only_migratable || row.badge_kind == 0) && folder_row_matches(row, query)
}

/// Rebuilds the visible left-list model from the full model using the current search text.
fn apply_folder_filter(st: &Rc<AppState>) {
    let query = st.folder_query.borrow().clone();
    let only_migratable = st.ui.get_only_migratable();
    let mut shown: Vec<FolderRow> = Vec::with_capacity(st.model.row_count());
    for i in 0..st.model.row_count() {
        if let Some(row) = st.model.row_data(i) {
            if folder_row_visible(&row, &query, only_migratable) {
                shown.push(row);
            }
        }
    }
    sort_folder_rows(
        &mut shown,
        st.sort_mode.get(),
        &st.batch_sizes.borrow(),
    );
    st.view_model.set_vec(shown);
    st.ui.set_folders_total(st.model.row_count() as i32);

    let cur = st.current_folder.borrow().clone();
    let mut selected = -1;
    if !st.batch_mode.get() && cur.is_some() {
        let cur_path = cur.unwrap_or_default();
        for i in 0..st.view_model.row_count() {
            if let Some(row) = st.view_model.row_data(i) {
                if same_path(&row.path, &cur_path) {
                    selected = i as i32;
                    break;
                }
            }
        }
    }
    st.ui.set_selected_index(selected);
}

fn schedule_batch_size(st: Rc<AppState>, path: String) {
    let key = size_key(&path);
    if st.batch_sizes.borrow().contains_key(&key) {
        return;
    }
    if !st.batch_size_started.borrow_mut().insert(key.clone()) {
        return;
    }
    let ui_weak = st.ui.as_weak();
    let worker_path = path.clone();
    std::thread::spawn(move || {
        let bytes = dir_stats(Path::new(&worker_path)).ok().map(|s| s.bytes);
        let _ = slint::invoke_from_event_loop(move || {
            if ui_weak.upgrade().is_none() {
                return;
            }
            let st_ui = current_state();
            st_ui.batch_sizes.borrow_mut().insert(key, bytes);
            refresh_batch_ui(&st_ui);
        });
    });
}

/// Drops queued (not yet started) list-size jobs when the list is replaced.
fn reset_pending_size_queue(st: &AppState) {
    let dropped: Vec<String> = st.size_queue.borrow_mut().drain(..).collect();
    let mut started = st.batch_size_started.borrow_mut();
    for p in dropped {
        started.remove(&size_key(&p));
    }
}

fn update_row_size_label(model: &VecModel<FolderRow>, path: &str, bytes: Option<u64>) {
    for i in 0..model.row_count() {
        if let Some(mut row) = model.row_data(i) {
            if same_path(&row.path, path) {
                // 只替换简版“大小 …”文本；点开后的详情文本（含文件数）保持不动。
                if row.size_text.starts_with("大小 ") {
                    row.size_text = match bytes {
                        Some(b) => format!("大小 {}", format_size(b)),
                        None => "大小 未知".to_string(),
                    }
                    .into();
                    model.set_row_data(i, row);
                }
                break;
            }
        }
    }
}

fn pump_size_queue(st: &Rc<AppState>) {
    loop {
        if st.size_inflight.get() >= 2 {
            break;
        }
        let next = st.size_queue.borrow_mut().pop_front();
        let Some(path) = next else {
            break;
        };
        if st.batch_sizes.borrow().contains_key(&size_key(&path)) {
            continue;
        }
        st.size_inflight.set(st.size_inflight.get() + 1);
        let ui_weak = st.ui.as_weak();
        let worker_path = path.clone();
        std::thread::spawn(move || {
            let bytes = dir_stats(Path::new(&worker_path)).ok().map(|s| s.bytes);
            let _ = slint::invoke_from_event_loop(move || {
                if ui_weak.upgrade().is_none() {
                    return;
                }
                let st_ui = current_state();
                st_ui
                    .size_inflight
                    .set(st_ui.size_inflight.get().saturating_sub(1));
                let key = size_key(&path);
                st_ui.batch_sizes.borrow_mut().insert(key, bytes);
                update_row_size_label(&st_ui.model, &path, bytes);
                let in_batch = st_ui.batch_mode.get()
                    && st_ui
                        .batch_selected
                        .borrow()
                        .iter()
                        .any(|p| same_path(p, &path));
                if in_batch {
                    refresh_batch_ui(&st_ui);
                } else {
                    apply_folder_filter(&st_ui);
                }
                pump_size_queue(&st_ui);
            });
        });
    }
}

/// 后台依次计算列表中可直接迁移 / 需要注意的文件夹大小，禁止迁移项不自动扫描。
fn queue_missing_row_sizes(st: &Rc<AppState>) {
    let mut added = false;
    for i in 0..st.model.row_count() {
        if let Some(mut row) = st.model.row_data(i) {
            if row.badge_kind >= 2 {
                continue;
            }
            let key = size_key(&row.path);
            if st.batch_sizes.borrow().contains_key(&key) {
                continue;
            }
            if !st.batch_size_started.borrow_mut().insert(key) {
                continue;
            }
            let path_for_queue = row.path.to_string();
            if row.size_text.starts_with("大小 ") {
                row.size_text = "大小 计算中…".into();
                st.model.set_row_data(i, row);
            }
            st.size_queue.borrow_mut().push_back(path_for_queue);
            added = true;
        }
    }
    if added {
        pump_size_queue(st);
    }
}

fn filter_status_text(shown: usize, total: usize, query_empty: bool, only_migratable: bool) -> String {
    if only_migratable {
        if query_empty {
            format!("仅显示可直接迁移的文件夹：{} 个（共 {} 个）", shown, total)
        } else {
            format!(
                "仅显示可直接迁移的文件夹：当前找到 {} 个（共 {} 个）",
                shown, total
            )
        }
    } else if query_empty {
        format!("已显示全部文件夹（共 {} 个）", total)
    } else {
        format!("搜索：当前找到 {} 个（共 {} 个）", shown, total)
    }
}

fn history_time_text(timestamp: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(timestamp, "%Y%m%d-%H%M%S-%3f")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(timestamp, "%Y%m%d-%H%M%S"))
        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| timestamp.to_string())
}

fn history_item_matches(h: &migrate::HistoryItem, query: &str) -> bool {
    let words: Vec<String> = query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    if words.is_empty() {
        return true;
    }
    let status = if h.undone { "已撤销" } else { "已执行" };
    let current = if h.undone { &h.old_path } else { &h.new_path };
    let exists = !current.is_empty() && Path::new(current).is_dir();
    let exists_text = if exists { "位置存在" } else { "位置不存在" };
    let direction = if h.cross_volume { "跨盘" } else { "同盘" };
    let hay = format!(
        "{} {} {} {} {} {} {} {}",
        history_time_text(&h.timestamp),
        h.timestamp,
        h.old_path,
        h.new_path,
        status,
        exists_text,
        direction,
        if exists { "" } else { "已丢失" }
    )
    .to_lowercase();
    words.iter().all(|w| hay.contains(w))
}

fn apply_history_filter(st: &Rc<AppState>) {
    let query = st.history_query.borrow().clone();
    let show_hidden = st.ui.get_history_show_hidden();
    let all = st.history_all.borrow();
    let mut shown: Vec<migrate::HistoryItem> = Vec::new();
    let mut total_visible = 0usize;
    let mut match_count = 0usize;
    for h in all.iter() {
        let matches = history_item_matches(h, &query);
        if !h.hidden {
            total_visible += 1;
            if matches {
                match_count += 1;
            }
        }
        if matches && (show_hidden || !h.hidden) {
            shown.push(h.clone());
        }
    }
    st.ui.set_history(ModelRc::from(Rc::new(VecModel::from(
        history_rows_to_ui(&shown),
    ))));
    st.ui.set_history_total(total_visible as i32);
    st.ui.set_history_match_count(match_count as i32);
}

fn reload_history(st: &Rc<AppState>) {
    let items = list_history(30);
    *st.history_all.borrow_mut() = items;
    st.ui
        .set_history_hidden_count(hidden_history_count() as i32);
    apply_history_filter(st);
}

fn refresh_data_dir_info(st: &Rc<AppState>) {
    let dir = data_dir();
    let path = path_to_string(&dir);
    let size = format_size(dir_stats(&dir).map(|s| s.bytes).unwrap_or(0));
    st.ui.set_data_dir_info(
        format!(
            "数据目录：{}（约 {}；卸载不会删除，可手动删除整个文件夹清理）",
            path, size
        )
        .into(),
    );
    st.ui
        .set_data_dir_summary(format!("数据目录：{}（当前约 {}）", path, size).into());
}

fn history_rows_to_ui(items: &[migrate::HistoryItem]) -> Vec<HistoryRow> {
    items
        .iter()
        .map(|h| {
            let time = history_time_text(&h.timestamp);
            let mut meta = format!("已自动改引用 {} 条", h.changed_count);
            if h.manual_count > 0 {
                meta.push_str(&format!(" · 仅提示 {} 条", h.manual_count));
            }
            meta.push_str(if h.cross_volume { " · 跨盘" } else { " · 同盘" });
            let current_path = if h.undone {
                h.old_path.clone()
            } else {
                h.new_path.clone()
            };
            let current_exists = !current_path.is_empty() && Path::new(&current_path).is_dir();
            let can_repair = !h.undone
                && !h.old_path.is_empty()
                && !h.new_path.is_empty()
                && Path::new(&h.new_path).is_dir()
                && !Path::new(&h.old_path).exists();
            HistoryRow {
                time: time.into(),
                old_path: h.old_path.clone().into(),
                new_path: h.new_path.clone().into(),
                current_path: current_path.into(),
                current_exists,
                meta: meta.into(),
                undone: h.undone,
                log_dir: h.log_dir.clone().into(),
                can_repair,
                hidden: h.hidden,
            }
        })
        .collect()
}

fn csv_cell(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn build_history_csv(items: &[migrate::HistoryItem]) -> String {
    let mut out = String::from("\u{feff}时间,状态,原位置,当前位置,自动修改引用数,仅提示引用数,方式,日志文件夹\r\n");
    for h in items {
        let current = if h.undone { &h.old_path } else { &h.new_path };
        let cells = [
            history_time_text(&h.timestamp),
            if h.undone { "已撤销".to_string() } else { "已执行".to_string() },
            h.old_path.clone(),
            current.clone(),
            h.changed_count.to_string(),
            h.manual_count.to_string(),
            if h.cross_volume { "跨盘".to_string() } else { "同盘".to_string() },
            h.log_dir.clone(),
        ];
        out.push_str(
            &cells
                .iter()
                .map(|c| csv_cell(c))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push_str("\r\n");
    }
    out
}

fn export_history_csv(items: &[migrate::HistoryItem]) -> Result<std::path::PathBuf, String> {
    let dir = data_dir().join("exports");
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建导出目录: {}", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut path = dir.join(format!("迁移记录_{}.csv", stamp));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("迁移记录_{}_{}.csv", stamp, n));
        n += 1;
    }
    fs::write(&path, build_history_csv(items).as_bytes())
        .map_err(|e| format!("写入导出文件失败: {}", e))?;
    Ok(path)
}

fn update_row_for_detail(model: &VecModel<FolderRow>, d: &DetailData) {
    let n = model.row_count();
    for i in 0..n {
        if let Some(row) = model.row_data(i) {
            if same_path(&row.path, &d.path) {
                let occupied = !d.occupants.is_empty();
                let mut status = if occupied {
                    let mut names: Vec<String> = Vec::new();
                    for o in &d.occupants {
                        if !names.contains(&o.name) {
                            names.push(o.name.clone());
                        }
                    }
                    let shown = if names.len() > 3 {
                        format!("{} 等 {} 个程序", names[..3].join("、"), names.len())
                    } else {
                        names.join("、")
                    };
                    format!("占用中：{}", shown)
                } else {
                    "未被占用".to_string()
                };
                if !d.references.is_empty() {
                    status.push_str(&format!(" · 引用 {}", d.references.len()));
                }
                if d.software_total > 0 {
                    status.push_str(&format!(" · 软件 {}", d.software_total));
                }
                let (badge, kind) = row_badge(d.risk_kind);
                let new_row = FolderRow {
                    path: row.path.clone(),
                    name: row.name.clone(),
                    size_text: d.size_text.clone().into(),
                    status_text: status.into(),
                    badge: badge.into(),
                    badge_kind: kind,
                    occupied,
                    checked: row.checked,
                };
                model.set_row_data(i, new_row);
                break;
            }
        }
    }
}

fn retarget_row(model: &VecModel<FolderRow>, from: &str, to: &str) {
    for i in 0..model.row_count() {
        if let Some(row) = model.row_data(i) {
            if same_path(&row.path, from) {
                let updated = FolderRow {
                    path: to.into(),
                    name: display_name(to).into(),
                    size_text: "大小 —".into(),
                    // 不写“正在重新扫描”：批量迁移/批量撤销后只会重扫当前选中的那一行，
                    // 其它行会被永远留在“正在重新扫描…”的假状态里。
                    status_text: String::new().into(),
                    badge: "".into(),
                    badge_kind: 0,
                    occupied: false,
                    checked: row.checked,
                };
                model.set_row_data(i, updated);
                break;
            }
        }
    }
}

fn compute_final(folder: &str, parent: &str) -> String {
    if folder.is_empty() || parent.is_empty() {
        String::new()
    } else {
        path_to_string(&Path::new(parent).join(display_name(folder)))
    }
}

fn target_space_text(path: &str) -> String {
    let p = path.trim();
    if p.is_empty() {
        return String::new();
    }
    match free_space_bytes(p) {
        Some(free) => match drive_letter(p) {
            Some(d) => format!(
                "目标磁盘 {}: 可用约 {}",
                d.to_ascii_uppercase(),
                format_size(free)
            ),
            None => format!("目标磁盘可用约 {}", format_size(free)),
        },
        None => String::new(),
    }
}

/// Target space line for single-folder mode. Cross-volume moves also compare
/// against the known folder size and the same 64 MB headroom used by migration.
fn single_space_text(st: &AppState, folder: &str, parent: &str) -> String {
    let base = target_space_text(parent);
    if base.is_empty() {
        return base;
    }
    let folder = clean_path_string(folder);
    if folder.is_empty() {
        return base;
    }
    match (drive_letter(&folder), drive_letter(parent.trim())) {
        (Some(a), Some(b)) if a.eq_ignore_ascii_case(&b) => {
            return format!("{} · 同盘移动，无需额外复制空间", base)
        }
        (Some(_), Some(_)) => {}
        _ => return base,
    }
    let cached = st
        .batch_sizes
        .borrow()
        .get(&size_key(&folder))
        .cloned()
        .flatten();
    let Some(size) = cached else {
        return base;
    };
    let Some(free) = free_space_bytes(parent) else {
        return base;
    };
    let need = size.saturating_add(64 * 1024 * 1024);
    if free < need {
        format!(
            "{} · 跨盘复制约 {}，可能放不下（另需预留 64 MB 余量）",
            base,
            format_size(size)
        )
    } else {
        format!(
            "{} · 跨盘复制约 {}，空间足够，迁移后约剩 {}",
            base,
            format_size(size),
            format_size(free.saturating_sub(size))
        )
    }
}

/// Validates a target folder for single-folder mode and returns
/// (final path, ready, inline error text).
fn validate_single_target(folder: &str, parent: &str) -> (String, bool, String) {
    let parent = clean_path_string(parent);
    let final_path = compute_final(folder, &parent);
    if parent.is_empty() {
        return (final_path, false, String::new());
    }
    if !Path::new(&parent).is_dir() {
        return (
            final_path,
            false,
            "目标文件夹不存在或不可用，请检查路径".to_string(),
        );
    }
    if !folder.is_empty() && same_path(&final_path, folder) {
        return (
            final_path,
            false,
            "目标位置与原位置相同，请更换目标文件夹".to_string(),
        );
    }
    (final_path, true, String::new())
}

/// Refreshes all target-related UI fields for single-folder mode so every
/// entry point (picker, typed path, drag-drop, rescan) behaves the same.
fn update_single_target(st: &AppState, folder: &str, parent: &str) {
    let parent = clean_path_string(parent);
    let (final_path, ready, error) = validate_single_target(folder, &parent);
    let space = if ready {
        single_space_text(st, folder, &parent)
    } else {
        String::new()
    };
    st.ui.set_target_final(final_path.into());
    st.ui.set_target_space(space.into());
    st.ui.set_target_ready(ready);
    st.ui.set_target_error(error.into());
}

/// Validates the batch target parent; the only per-item check needed here is
/// the single-selection "target equals source" case.
fn validate_batch_target(selected: &[String], parent: &str) -> (String, bool, String) {
    let parent = clean_path_string(parent);
    if parent.is_empty() {
        return (parent, false, String::new());
    }
    if !Path::new(&parent).is_dir() {
        return (
            parent,
            false,
            "目标文件夹不存在或不可用，请检查路径".to_string(),
        );
    }
    if selected.len() == 1 && same_path(&compute_final(&selected[0], &parent), &selected[0]) {
        return (
            parent,
            false,
            "目标位置与原位置相同，请更换目标文件夹".to_string(),
        );
    }
    (parent, true, String::new())
}

fn window_size_file() -> std::path::PathBuf {
    data_dir().join("window_size.txt")
}

const DEFAULT_WIN_W: f32 = 1220.0;
const DEFAULT_WIN_H: f32 = 800.0;
const MIN_WIN_W: f32 = 1100.0;
const MIN_WIN_H: f32 = 700.0;
const MAX_WIN_W: f32 = 2400.0;
const MAX_WIN_H: f32 = 1500.0;

fn normalize_window_size(w: f32, h: f32) -> (f32, f32) {
    if !w.is_finite() || !h.is_finite() {
        return (DEFAULT_WIN_W, DEFAULT_WIN_H);
    }
    (
        w.round().clamp(MIN_WIN_W, MAX_WIN_W),
        h.round().clamp(MIN_WIN_H, MAX_WIN_H),
    )
}

fn parse_window_size(text: &str) -> Option<(f32, f32)> {
    let s = text.trim();
    let (a, b) = s
        .split_once(|c| c == 'x' || c == 'X' || c == ',')
        .or_else(|| s.split_once(char::is_whitespace))?;
    let w: f32 = a.trim().parse().ok()?;
    let h: f32 = b.trim().parse().ok()?;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some(normalize_window_size(w, h))
}

fn load_window_size() -> (f32, f32) {
    fs::read_to_string(window_size_file())
        .ok()
        .and_then(|s| parse_window_size(&s))
        .unwrap_or((DEFAULT_WIN_W, DEFAULT_WIN_H))
}

fn window_maximized_file() -> std::path::PathBuf {
    data_dir().join("window_maximized.txt")
}

fn load_window_maximized() -> bool {
    fs::read_to_string(window_maximized_file())
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

fn save_window_maximized(on: bool) {
    let _ = fs::write(window_maximized_file(), if on { "1" } else { "0" });
}

fn save_window_size(w: f32, h: f32) {
    if !w.is_finite() || !h.is_finite() || w < 200.0 || h < 200.0 {
        return;
    }
    let (w, h) = normalize_window_size(w, h);
    let _ = fs::write(window_size_file(), format!("{}x{}", w.round() as i32, h.round() as i32));
}

/// Remembers the last picked migration target folder so the next launch starts with it filled in.
fn last_target_file() -> std::path::PathBuf {
    data_dir().join("last_target.txt")
}

fn load_last_target() -> String {
    let s = fs::read_to_string(last_target_file()).unwrap_or_default();
    let s = clean_path_string(s.trim());
    if !s.is_empty() && Path::new(&s).is_dir() {
        s
    } else {
        String::new()
    }
}

fn save_last_target(parent: &str) {
    let p = clean_path_string(parent);
    if p.is_empty() || !Path::new(&p).is_dir() {
        return;
    }
    let _ = fs::write(last_target_file(), p);
}

/// Syncs the batch selection (left rows' check marks, selected list, sizes and count) to the UI.
fn refresh_batch_ui(st: &Rc<AppState>) {
    let sel = st.batch_selected.borrow().clone();
    for i in 0..st.model.row_count() {
        if let Some(row) = st.model.row_data(i) {
            let want = sel.iter().any(|p| same_path(p, &row.path));
            if row.checked != want {
                let mut r = row;
                r.checked = want;
                st.model.set_row_data(i, r);
            }
        }
    }

    let sizes = st.batch_sizes.borrow().clone();
    let mut total_bytes: u64 = 0;
    let mut unknown_count = 0usize;
    let mut pending_count = 0usize;
    let mut items: Vec<BatchItem> = Vec::with_capacity(sel.len());
    let mut pending_paths: Vec<String> = Vec::new();
    for p in &sel {
        let key = size_key(p);
        let size_text = match sizes.get(&key) {
            Some(Some(bytes)) => {
                total_bytes = total_bytes.saturating_add(*bytes);
                format_size(*bytes)
            }
            Some(None) => {
                unknown_count += 1;
                "大小未知".to_string()
            }
            None => {
                pending_count += 1;
                pending_paths.push(p.clone());
                "正在计算…".to_string()
            }
        };
        items.push(BatchItem {
            path: p.clone().into(),
            name: display_name(p).into(),
            size_text: size_text.into(),
        });
    }

    st.ui
        .set_batch_items(ModelRc::from(Rc::new(VecModel::from(items))));
    let summary = if sel.is_empty() {
        "已选 0 个".to_string()
    } else if pending_count > 0 {
        format!("已选 {} 个 · 正在计算大小…", sel.len())
    } else if unknown_count > 0 {
        format!(
            "已选 {} 个 · 合计至少约 {}{}",
            sel.len(),
            format_size(total_bytes),
            if unknown_count > 0 {
                format!("（{} 个大小未知）", unknown_count)
            } else {
                String::new()
            }
        )
    } else {
        format!(
            "已选 {} 个 · 合计约 {}",
            sel.len(),
            format_size(total_bytes)
        )
    };
    st.ui.set_batch_summary(summary.into());

    let (parent, target_ready, target_error) =
        validate_batch_target(&sel, &st.ui.get_target_parent().to_string());
    st.ui.set_target_ready(target_ready);
    st.ui.set_target_error(target_error.into());
    let base_space = if target_ready {
        target_space_text(&parent)
    } else {
        String::new()
    };
    if sel.is_empty() || !target_ready {
        st.ui.set_target_space(base_space.into());
    } else {
        let extra = if pending_count > 0 {
            "已选文件夹大小正在计算…".to_string()
        } else if unknown_count > 0 {
            format!(
                "已选合计至少约 {}（{} 个大小未知）",
                format_size(total_bytes),
                unknown_count
            )
        } else if let Some(free) = free_space_bytes(&parent) {
            if total_bytes > free {
                format!(
                    "已选合计约 {}，可能超过目标磁盘剩余空间",
                    format_size(total_bytes)
                )
            } else {
                format!(
                    "已选合计约 {}，目标磁盘空间足够（迁移后约剩至少 {}）",
                    format_size(total_bytes),
                    format_size(free.saturating_sub(total_bytes))
                )
            }
        } else {
            format!("已选合计约 {}", format_size(total_bytes))
        };
        let combined = if base_space.is_empty() {
            extra
        } else if extra.is_empty() {
            base_space.clone()
        } else {
            format!("{} · {}", base_space, extra)
        };
        st.ui.set_target_space(combined.into());
    }

    let path_strings: Vec<slint::SharedString> = sel.iter().map(|s| s.as_str().into()).collect();
    st.ui
        .set_batch_selected(ModelRc::from(Rc::new(VecModel::from(path_strings))));

    for p in pending_paths {
        schedule_batch_size(st.clone(), p);
    }
    apply_folder_filter(st);
    apply_target_drives(st);
}

fn build_batch_plan_lines(
    plans: &[MigrationPlan],
    parent: &str,
) -> (Vec<PlanLine>, String, bool) {
    let mut lines: Vec<PlanLine> = Vec::new();
    let mut push = |text: String, kind: i32| {
        lines.push(PlanLine {
            text: text.into(),
            kind,
        });
    };
    let total_bytes: u64 = plans.iter().map(|p| p.stats.bytes).sum();
    let total_files: u64 = plans.iter().map(|p| p.stats.files).sum();
    push(
        format!(
            "共 {} 个文件夹，合计 {}（{} 个文件）；统一放到：{}",
            plans.len(),
            format_size(total_bytes),
            total_files,
            parent
        ),
        0,
    );
    let mut any_blocking = false;
    let mut any_close = false;
    for (i, p) in plans.iter().enumerate() {
        let name = display_name(&p.old_path);
        let blocked = !p.eligible_for_preview;
        if blocked {
            any_blocking = true;
        }
        push(
            format!(
                "【{}】{}：{} → {}",
                i + 1,
                name,
                p.old_path,
                p.new_path
            ),
            if blocked { 2 } else { 0 },
        );
        if p.risk_level >= 2 {
            push(format!("{}：{}：{}", name, p.risk_title, p.risk_note), 2);
        }
        for issue in &p.structural_issues {
            push(format!("{}：{}", name, issue), 2);
        }
        for occ in &p.occupants {
            any_close = true;
            push(
                format!(
                    "{}：程序正在占用 {}（PID {}）{}",
                    name, occ.name, occ.pid, occ.exe
                ),
                2,
            );
        }
        for w in &p.close_warnings {
            push(format!("{}：{}", name, w), 1);
        }
        for r in &p.auto_refs {
            push(
                format!("{}：将自动修改 [{}] {}", name, r.kind, r.source),
                3,
            );
        }
        for r in &p.manual_refs {
            push(
                format!(
                    "{}：仅提示（不会自动改）[{}] {}",
                    name, r.kind, r.source
                ),
                1,
            );
        }
        for w in &p.warnings {
            push(format!("{}：{}", name, w), 1);
        }
    }
    push(
        "确认后会逐个再次检查占用；任一个仍有程序占用会立刻停止该文件夹的迁移，不会自动结束进程。".into(),
        1,
    );
    push(
        "每个文件夹迁移后都会备份并记录日志，可用底部“撤销上次迁移”一次全部恢复；若中途某个失败，会停下并列出已完成项。".into(),
        0,
    );
    let note = if any_blocking {
        "部分文件夹存在阻止迁移的问题，请先处理，或取消勾选有问题的文件夹后再试。".to_string()
    } else if any_close {
        "请先关闭上面提到的程序，再点击“继续迁移”。".to_string()
    } else {
        "没有发现正在占用它们的程序；将按上面列出的顺序依次迁移，过程中会再次检查占用。".to_string()
    };
    (lines, note, !any_blocking)
}

fn move_mode_text(cross_volume: bool) -> &'static str {
    if cross_volume {
        "跨盘：先复制到新位置并逐个校验，再删除原目录"
    } else {
        "同盘：直接重命名文件夹，不复制文件"
    }
}

fn refs_summary_text(auto_count: usize, manual_count: usize) -> String {
    let mut text = if auto_count == 0 {
        "没有可自动修改的引用".to_string()
    } else {
        format!("将自动修改 {} 条引用并先备份", auto_count)
    };
    if manual_count > 0 {
        text.push_str(&format!(
            "；另有 {} 条仅提示，需要你手动检查",
            manual_count
        ));
    }
    text
}

fn single_confirm_summary(plan: &MigrationPlan) -> Vec<String> {
    vec![
        format!(
            "原位置 → 新位置：{}  →  {}",
            plan.old_path, plan.new_path
        ),
        format!(
            "大小约 {}（{} 个文件、{} 个子文件夹）· {}",
            format_size(plan.stats.bytes),
            plan.stats.files,
            plan.stats.dirs,
            move_mode_text(plan.cross_volume)
        ),
        refs_summary_text(plan.auto_refs.len(), plan.manual_refs.len()),
    ]
}

fn batch_confirm_summary(plans: &[MigrationPlan], parent: &str) -> Vec<String> {
    let total_bytes: u64 = plans.iter().map(|p| p.stats.bytes).sum();
    let total_files: u64 = plans.iter().map(|p| p.stats.files).sum();
    let total_dirs: u64 = plans.iter().map(|p| p.stats.dirs).sum();
    let auto_refs: usize = plans.iter().map(|p| p.auto_refs.len()).sum();
    let manual_refs: usize = plans.iter().map(|p| p.manual_refs.len()).sum();
    let cross_count = plans.iter().filter(|p| p.cross_volume).count();
    let mode = if plans.is_empty() {
        String::new()
    } else if cross_count == plans.len() {
        "全部跨盘：逐个复制并校验后再删除原目录".to_string()
    } else if cross_count == 0 {
        "全部同盘：直接重命名，不复制文件".to_string()
    } else {
        format!(
            "其中 {} 个跨盘（先复制校验再删原目录）、{} 个同盘（直接重命名）",
            cross_count,
            plans.len() - cross_count
        )
    };
    vec![
        format!("共 {} 个文件夹 → 目标文件夹：{}", plans.len(), parent),
        format!(
            "合计约 {}（{} 个文件、{} 个子文件夹）· {}",
            format_size(total_bytes),
            total_files,
            total_dirs,
            mode
        ),
        refs_summary_text(auto_refs, manual_refs),
    ]
}

fn shared_strings(lines: &[String]) -> ModelRc<slint::SharedString> {
    ModelRc::from(Rc::new(VecModel::from(
        lines
            .iter()
            .map(|s| s.as_str().into())
            .collect::<Vec<slint::SharedString>>(),
    )))
}

fn start_select(st: Rc<AppState>, path: String) {
    if st.ui.get_busy() {
        return;
    }
    if st.batch_mode.get() {
        // Leaving batch mode by inspecting a folder keeps the pick list so the
        // user can return to batch mode without re-selecting everything.
        st.batch_mode.set(false);
        st.ui.set_batch_mode(false);
    }
    let path = clean_path_string(&path);
    if !Path::new(&path).is_dir() {
        show_result(&st, "无法打开", "所选路径不存在或不是文件夹。", false);
        return;
    }
    if let Some(letter) = drive_letter(&path) {
        let active = format!("{}:\\", letter.to_ascii_uppercase());
        if st.ui.get_active_drive() != active {
            st.ui.set_active_drive(active.into());
            apply_drive_chips(&st.ui);
        }
    }
    *st.current_folder.borrow_mut() = Some(path.clone());
    let remembered_parent = st.ui.get_target_parent().to_string();
    update_single_target(&st, &path, &remembered_parent);
    let model = st.model.clone();
    let folder = path.clone();

    // ensure row exists and select it
    let mut idx = -1;
    for i in 0..model.row_count() {
        if let Some(r) = model.row_data(i) {
            if same_path(&r.path, &folder) {
                idx = i as i32;
                break;
            }
        }
    }
    if idx < 0 {
        let (lvl, _, _) = risk_info(&folder);
        let (badge, kind) = row_badge(lvl);
        model.insert(
            0,
            RowData {
                path: folder.clone(),
                name: display_name(&folder),
                size_text: "大小 —".into(),
                status_text: "正在扫描…".into(),
                badge,
                badge_kind: kind,
                occupied: false,
                checked: false,
            }
            .into_row(),
        );
        // A newly added folder should not stay hidden by an old search keyword.
        st.folder_query.borrow_mut().clear();
        st.ui.set_folder_query("".into());
    }
    apply_folder_filter(&st);
    st.ui.set_has_selection(false);
    st.ui.set_busy_text("正在检查占用与路径引用…".into());
    st.ui.set_busy(true);
    st.ui
        .set_status_text(format!("正在检查：{}", folder).into());

    let ui_weak = st.ui.as_weak();
    std::thread::spawn(move || {
        let result: Result<DetailData, String> = (|| {
            let (lvl, title, note) = risk_info(&folder);
            let stats = dir_stats(Path::new(&folder)).ok();
            let size_text = stats
                .as_ref()
                .map(|s| {
                    format!(
                        "{} · {} 个文件{}",
                        format_size(s.bytes),
                        s.files,
                        if s.errors > 0 {
                            format!(" · {} 个无法读取", s.errors)
                        } else {
                            String::new()
                        }
                    )
                })
                .unwrap_or_else(|| "大小未知".to_string());
            let (usages, procs) = enumerate_file_handles()?;
            let occ = occupants_for_folder(&folder, &usages, &procs);
            let refs = scan_references(&folder);
            let (sw_uses, sw_total) = software::matches_for_folder(&folder, 12);
            Ok(DetailData {
                path: folder.clone(),
                name: display_name(&folder),
                size_text,
                size_bytes: stats.as_ref().map(|s| s.bytes),
                risk_title: title,
                risk_note: note,
                risk_kind: lvl,
                occupants: occ,
                references: refs,
                software: sw_uses,
                software_total: sw_total,
                can_migrate: lvl < 2,
            })
        })();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(_ui) = ui_weak.upgrade() {
                let st_ui = current_state();
                let ui = st_ui.ui.clone();
                ui.set_busy(false);
                match result {
                    Ok(d) => {
                        if let Some(bytes) = d.size_bytes {
                            st_ui
                                .batch_sizes
                                .borrow_mut()
                                .insert(size_key(&d.path), Some(bytes));
                        }
                        update_row_for_detail(&st_ui.model, &d);
                        apply_folder_filter(&st_ui);
                        let parent_now = ui.get_target_parent().to_string();
                        update_single_target(&st_ui, &d.path, &parent_now);
                        apply_target_drives(&st_ui);
                        let mut status = if d.occupants.is_empty() {
                            if d.references.is_empty() {
                                format!("已检查：{} · 未被占用 · 未发现路径引用", d.name)
                            } else {
                                format!(
                                    "已检查：{} · 未被占用 · 发现 {} 条路径引用",
                                    d.name,
                                    d.references.len()
                                )
                            }
                        } else {
                            format!(
                                "已检查：{} · 被 {} 个程序占用，请关闭相关程序后重新扫描",
                                d.name,
                                d.occupants.len()
                            )
                        };
                        if d.software_total > 0 {
                            status.push_str(&format!(" · 关联 {} 个本机软件", d.software_total));
                        }
                        ui.set_status_text(status.into());
                        ui.set_detail(detail_to_ui(d));
                        ui.set_has_selection(true);
                    }
                    Err(e) => {
                        ui.set_status_text(format!("扫描失败：{}", e).into());
                        show_result(&st_ui, "扫描失败", &e, false);
                    }
                }
            }
        });
    });
}

/// Rough pixel height for the result dialog text (width 660, font 13, line-height 1.4).
/// Slint's own preferred-height is unreliable inside the scrollable area, so we
/// estimate it here to avoid a big empty gap above short messages.
fn estimate_result_height(msg: &str) -> i32 {
    const FONT: f32 = 13.0;
    // 偏保守估算：实际可用宽度小于 660px（滚动条/边距），中文标点与英文字符按更宽计，
    // 宁可多留一点空白，也避免最后一行或日志路径被裁掉。
    const MAX_W: f32 = 560.0;
    let mut lines = 0usize;
    for para in msg.split('\n') {
        let mut w = 0.0f32;
        for ch in para.chars() {
            w += if ch.is_ascii() { FONT * 0.64 } else { FONT * 1.06 };
        }
        lines += ((w / MAX_W).ceil() as usize).max(1);
    }
    ((lines as f32) * FONT * 1.8).ceil() as i32 + 32
}

fn show_result(st: &AppState, title: &str, message: &str, ok: bool) {
    st.ui.set_result_title(title.into());
    st.ui.set_result_message(message.into());
    st.ui.set_result_text_height(estimate_result_height(message));
    st.ui.set_result_notice("".into());
    st.ui.set_result_copy_feedback("".into());
    st.ui.set_result_clear_failed(false);
    st.ui.set_result_ok(ok);
    st.ui.set_result_log_dir("".into());
    st.ui.set_result_open_path("".into());
    st.ui.set_result_open(true);
}

fn show_result_with_notice(st: &AppState, title: &str, message: &str, ok: bool) {
    show_result(st, title, message, ok);
    st.ui.set_result_notice(REFERENCE_UPDATE_NOTICE.into());
}

fn set_copy_feedback(st: &Rc<AppState>, text: String, seconds: u64) {
    let seq = st.copy_feedback_seq.get().wrapping_add(1);
    st.copy_feedback_seq.set(seq);
    st.ui.set_result_copy_feedback(text.clone().into());
    let ui_weak = st.ui.as_weak();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(seconds));
        let _ = slint::invoke_from_event_loop(move || {
            if ui_weak.upgrade().is_none() {
                return;
            }
            let st_ui = current_state();
            if st_ui.copy_feedback_seq.get() == seq
                && st_ui.ui.get_result_copy_feedback().as_str() == text
            {
                st_ui.ui.set_result_copy_feedback("".into());
            }
        });
    });
}

fn start_clear_user_data(st: Rc<AppState>) {
    if st.ui.get_busy() {
        return;
    }
    st.ui.set_history_clear_data_open(false);
    st.ui.set_busy_text("正在清理全部用户数据…".into());
    st.ui.set_busy(true);
    let ui_weak = st.ui.as_weak();
    let before_bytes = dir_stats(&data_dir()).map(|s| s.bytes).unwrap_or(0);
    std::thread::spawn(move || {
        let res = clear_all_user_data();
        let _ = slint::invoke_from_event_loop(move || {
            if ui_weak.upgrade().is_none() {
                return;
            }
            let st_ui = current_state();
            let ui = st_ui.ui.clone();
            ui.set_busy(false);
            match res {
                Ok(report) => {
                    ui.set_history_show_hidden(false);
                    reload_history(&st_ui);
                    ui.set_can_undo(false);
                    st_ui.software_all.borrow_mut().clear();
                    refresh_data_dir_info(&st_ui);
                    if report.failed_paths.is_empty() {
                        ui.set_status_text(
                            "已清理全部用户数据（日志、备份与撤销记录已删除）".into(),
                        );
                        show_result(
                            &st_ui,
                            "已清理全部用户数据",
                            &format!(
                                "已删除数据目录中的全部内容（清理前约 {}），包括迁移日志、报告、导出记录、引用备份、撤销记录、软件图标缓存和界面设置。\n\n已经迁移好的文件夹本身不受影响；之前迁移的文件夹现在无法再一键撤销，但可重新开始新的迁移。",
                                format_size(before_bytes)
                            ),
                            true,
                        );
                    } else {
                        let total_failed = report.failed_paths.len();
                        let shown: Vec<String> =
                            report.failed_paths.iter().take(12).cloned().collect();
                        let mut list = shown.join("\n");
                        if total_failed > 12 {
                            list.push_str(&format!("\n… 另有 {} 项未列出", total_failed - 12));
                        }
                        ui.set_status_text("部分用户数据未能清理（其余内容已删除）".into());
                        show_result(
                            &st_ui,
                            "部分用户数据未能清理",
                            &format!(
                                "已删除 {} 项数据（清理前约 {}），但有 {} 项无法删除，可能正被其他程序占用或没有权限：\n\n{}\n\n其余数据已继续清理。请关闭占用这些文件的程序后点击“重试清理”，或手动打开数据目录删除以上项目。",
                                report.removed_entries,
                                format_size(before_bytes),
                                total_failed,
                                list
                            ),
                            false,
                        );
                        ui.set_result_clear_failed(true);
                    }
                }
                Err(e) => {
                    ui.set_status_text(format!("清理用户数据失败：{}", e).into());
                    show_result(&st_ui, "清理用户数据失败", &e, false);
                }
            }
        });
    });
}

fn build_plan_lines(plan: &MigrationPlan) -> (Vec<PlanLine>, String, bool) {
    let mut lines: Vec<PlanLine> = Vec::new();
    let mut push = |text: String, kind: i32| {
        lines.push(PlanLine {
            text: text.into(),
            kind,
        });
    };
    if plan.risk_level >= 2 {
        push(format!("{}：{}", plan.risk_title, plan.risk_note), 2);
    }
    for issue in &plan.structural_issues {
        push(issue.clone(), 2);
    }
    for occ in &plan.occupants {
        push(
            format!("程序正在占用：{}（PID {}） {}", occ.name, occ.pid, occ.exe),
            2,
        );
    }
    for w in &plan.close_warnings {
        push(w.clone(), 1);
    }
    push(
        format!(
            "移动文件夹：{} → {}",
            display_name(&plan.old_path),
            plan.new_path
        ),
        0,
    );
    push(
        format!(
            "大小 {}（{} 个文件，{} 个子目录）；方式：{}",
            format_size(plan.stats.bytes),
            plan.stats.files,
            plan.stats.dirs,
            if plan.cross_volume {
                "跨盘：复制 → 校验 → 改引用 → 删除原目录"
            } else {
                "同盘：重命名移动"
            }
        ),
        0,
    );
    if plan.cross_volume {
        if let Some(free) = plan.free_bytes {
            push(
                format!(
                    "目标磁盘剩余空间约 {}，本次复制需要约 {}（另留 64 MB 余量）",
                    format_size(free),
                    format_size(plan.stats.bytes)
                ),
                0,
            );
        }
    }
    if plan.auto_refs.is_empty() {
        push("没有发现可自动修改的路径引用".into(), 0);
    } else {
        for r in &plan.auto_refs {
            push(format!("将自动修改 [{}] {}", r.kind, r.source), 3);
        }
    }
    for r in &plan.manual_refs {
        push(format!("仅提示（不会自动改）[{}] {}", r.kind, r.source), 1);
    }
    for w in &plan.warnings {
        push(w.clone(), 1);
    }
    push(
        "确认后会再次检查占用；若仍有程序占用会立刻停止，不会自动结束进程。".into(),
        1,
    );
    push(
        "移动前会备份可修改的引用；任一步失败会自动恢复；成功后可用底部“撤销上次迁移”回滚。".into(),
        0,
    );

    let has_blocking = plan.risk_level >= 2 || !plan.structural_issues.is_empty();
    let note = if has_blocking {
        "存在阻止迁移的问题，请先处理或更换目标位置。".to_string()
    } else if !plan.occupants.is_empty() {
        "请先关闭上面提到的程序，再点击“继续迁移”。".to_string()
    } else {
        "没有发现正在占用它的程序；点击“确认迁移”后开始，过程中会再次检查占用。".to_string()
    };
    (lines, note, !has_blocking)
}

/// Shows the system folder picker in a worker thread so the main window stays responsive
/// ("未响应" ghost window appears when calling the external dialog on the UI thread).
fn choose_folder_async<F>(title: &'static str, done: F)
where
    F: FnOnce(&Rc<AppState>, Option<String>) + Send + 'static,
{
    let st = current_state();
    if st.ui.get_busy() {
        return;
    }
    st.ui.set_busy_text("请在弹出的窗口中选择文件夹…".into());
    st.ui.set_busy_progress(-1);
    st.ui.set_busy(true);
    std::thread::spawn(move || {
        let res = choose_folder_dialog(title);
        let _ = slint::invoke_from_event_loop(move || {
            let st = current_state();
            st.ui.set_busy(false);
            done(&st, res);
        });
    });
}

fn proceed_drop(st: &Rc<AppState>, folder: String, parent: String) {
    let parent = clean_path_string(&parent);
    update_single_target(st, &folder, &parent);
    let final_path = compute_final(&folder, &parent);
    if same_path(&final_path, &folder) {
        show_result(
            st,
            "无法迁移",
            "拖入的位置和原位置相同，请先选择其他目标位置。",
            false,
        );
        return;
    }
    st.ui
        .set_status_text(format!("已拖到右侧：目标 {}", final_path).into());
    start_preview(
        st.clone(),
        folder,
        parent,
        "正在按拖入的目标位置预演…",
        "拖拽预演已生成，请确认",
    );
}

fn start_preview(
    st: Rc<AppState>,
    folder: String,
    parent: String,
    busy_text: &'static str,
    done_status: &'static str,
) {
    if st.ui.get_busy() {
        return;
    }
    let folder = clean_path_string(&folder);
    let parent = clean_path_string(&parent);
    if folder.is_empty() || parent.is_empty() {
        show_result(&st, "无法预演", "请先选择要迁移的文件夹和目标位置。", false);
        return;
    }
    if !Path::new(&parent).is_dir() {
        show_result(&st, "无法预演", "目标文件夹不存在或不可用，请检查路径。", false);
        return;
    }
    st.ui.set_confirm_open(false);
    st.ui.set_busy_text(busy_text.into());
    st.ui.set_busy(true);
    st.ui
        .set_status_text(format!("正在预演：{} → {}", folder, parent).into());
    let ui_weak = st.ui.as_weak();
    std::thread::spawn(move || {
        let res: Result<MigrationPlan, String> = (|| {
            let (usages, procs) = enumerate_file_handles()?;
            Ok(preview_migration(&folder, &parent, &usages, &procs))
        })();
        let _ = slint::invoke_from_event_loop(move || {
            if ui_weak.upgrade().is_none() {
                return;
            }
            let st_ui = current_state();
            let ui = st_ui.ui.clone();
            ui.set_busy(false);
            match res {
                Ok(plan) => {
                    let (lines, note, enabled) = build_plan_lines(&plan);
                    let summary = single_confirm_summary(&plan);
                    ui.set_confirm_title(
                        if enabled {
                            "迁移预演"
                        } else {
                            "迁移预演（存在阻止项）"
                        }
                        .into(),
                    );
                    ui.set_confirm_summary(shared_strings(&summary));
                    ui.set_confirm_note(note.into());
                    ui.set_confirm_action_label(
                        if plan.occupants.is_empty() {
                            "确认迁移"
                        } else {
                            "我已关闭相关程序，继续迁移"
                        }
                        .into(),
                    );
                    ui.set_confirm_enabled(enabled);
                    ui.set_plan_lines(ModelRc::from(Rc::new(VecModel::from(lines))));
                    ui.set_target_final(plan.new_path.clone().into());
                    st_ui.batch_sizes.borrow_mut().insert(
                        size_key(&plan.old_path),
                        Some(plan.stats.bytes),
                    );
                    ui.set_target_space(
                        single_space_text(&st_ui, &plan.old_path, &plan.target_parent).into(),
                    );
                    ui.set_target_ready(true);
                    ui.set_target_error("".into());
                    save_last_target(&clean_path_string(&plan.target_parent));
                    ui.set_confirm_open(true);
                    ui.set_status_text(done_status.into());
                    *st_ui.last_plan.borrow_mut() = Some(plan);
                    *st_ui.last_batch.borrow_mut() = None;
                }
                Err(e) => {
                    ui.set_status_text(format!("预演失败：{}", e).into());
                    show_result(&st_ui, "预演失败", &e, false);
                }
            }
        });
    });
}

fn start_software_scan(st: Rc<AppState>) {
    if st.ui.get_busy() {
        return;
    }
    st.ui.set_busy_text("正在识别本机软件…".into());
    st.ui.set_busy(true);
    st.ui
        .set_status_text("正在识别本机安装的软件及其文件夹…".into());
    let ui_weak = st.ui.as_weak();
    std::thread::spawn(move || {
        let res = software::reload();
        let _ = slint::invoke_from_event_loop(move || {
            if ui_weak.upgrade().is_none() {
                return;
            }
            let st_ui = current_state();
            let ui = st_ui.ui.clone();
            ui.set_busy(false);
            match res {
                Ok(list) => {
                    let total = list.len();
                    let installed = list.iter().filter(|s| s.installed).count();
                    let shortcut = total.saturating_sub(installed);
                    *st_ui.software_all.borrow_mut() = list.clone();
                    let query = st_ui.software_query.borrow().clone();
                    apply_software_filter(&st_ui, &query);
                    ui.set_status_text(
                        format!(
                            "识别到 {} 个本机软件：安装版 {} 个，快捷方式 {} 个（安装版目录只读，禁止自动迁移）",
                            total, installed, shortcut
                        )
                        .into(),
                    );
                }
                Err(e) => {
                    ui.set_status_text(format!("识别本机软件失败：{}", e).into());
                    show_result(
                        &st_ui,
                        "识别失败",
                        &format!("识别本机软件失败：{}", e),
                        false,
                    );
                }
            }
        });
    });
}

/// Drives the shared busy overlay progress while a migration worker runs.
/// The worker updates `(stage, done, total)`; this timer polls it on the UI thread.
fn start_migration_progress(
    st: &Rc<AppState>,
    progress: Arc<Mutex<(String, u64, u64)>>,
    finished: Arc<AtomicBool>,
) {
    let ui_weak = st.ui.as_weak();
    let timer = Rc::new(slint::Timer::default());
    let timer_weak = Rc::downgrade(&timer);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(120),
        move || {
            if finished.load(Ordering::Relaxed) {
                if let Some(t) = timer_weak.upgrade() {
                    t.stop();
                }
                return;
            }
            let (stage, done, total) = progress.lock().unwrap().clone();
            if stage.is_empty() {
                return;
            }
            if let Some(ui) = ui_weak.upgrade() {
                if total > 0 {
                    let pct = ((done as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as i32;
                    ui.set_busy_progress(pct);
                    ui.set_busy_text(format!("{}… {}%", stage, pct).into());
                } else {
                    ui.set_busy_progress(-1);
                    ui.set_busy_text(format!("{}…", stage).into());
                }
            }
        },
    );
    *st.mig_timer.borrow_mut() = Some(timer);
}

fn main() {
    if !single_instance::acquire() {
        return;
    }
    let all_rows: Vec<FolderRow> = default_rows().into_iter().map(|r| r.into_row()).collect();
    let model = Rc::new(VecModel::from(all_rows.clone()));
    let view_model = Rc::new(VecModel::from(all_rows));
    let ui = Rc::new(AppWindow::new().expect("无法创建窗口"));
    let (win_w, win_h) = load_window_size();
    ui.window().set_size(slint::LogicalSize::new(win_w, win_h));
    if load_window_maximized() {
        ui.window().set_maximized(true);
    }
    {
        let ui_weak = ui.as_weak();
        ui.window().on_close_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                if ui.window().is_maximized() {
                    // 最大化关闭时只记住“最大化”，保留恢复后的普通窗口大小。
                    save_window_maximized(true);
                } else {
                    let scale = ui.window().scale_factor();
                    let logical = ui.window().size().to_logical(scale);
                    save_window_size(logical.width, logical.height);
                    save_window_maximized(false);
                }
            }
            slint::CloseRequestResponse::HideWindow
        });
    }
    ui.set_folders(ModelRc::from(view_model.clone()));
    ui.set_folders_total(model.row_count() as i32);
    ui.set_detail(default_detail());
    ui.set_software(ModelRc::from(Rc::new(VecModel::from(Vec::<SoftwareRow>::new()))));
    apply_drive_chips(&ui);
    ui.set_can_undo(has_pending_undo());

    let state = Rc::new(AppState {
        ui: ui.clone(),
        model: model.clone(),
        view_model: view_model.clone(),
        folder_query: RefCell::new(String::new()),
        last_plan: RefCell::new(None),
        last_batch: RefCell::new(None),
        batch_mode: Cell::new(false),
        batch_selected: RefCell::new(Vec::new()),
        batch_sizes: RefCell::new(HashMap::new()),
        batch_size_started: RefCell::new(HashSet::new()),
        size_queue: RefCell::new(VecDeque::new()),
        size_inflight: Cell::new(0),
        current_folder: RefCell::new(None),
        pending_rescan: Cell::new(false),
        mig_timer: RefCell::new(None),
        software_all: RefCell::new(Vec::new()),
        software_query: RefCell::new(String::new()),
        history_all: RefCell::new(Vec::new()),
        history_query: RefCell::new(String::new()),
        sort_mode: Cell::new(0),
        pending_update: RefCell::new(None),
        copy_feedback_seq: Cell::new(0),
    });
    ui.set_version_text(format!("v{}", update::CURRENT_VERSION).into());

    STATE.with(|s| *s.borrow_mut() = Some(state.clone()));
    queue_missing_row_sizes(&state);
    apply_folder_filter(&state);
    let remembered_target = load_last_target();
    if !remembered_target.is_empty() {
        ui.set_target_parent(remembered_target.as_str().into());
        update_single_target(&state, "", &remembered_target);
    }
    apply_target_drives(&state);

    // Preload installed-software list in the background so the window shows up instantly.
    {
        let ui_weak = ui.as_weak();
        std::thread::spawn(move || {
            let list = software::all();
            if list.is_empty() {
                return;
            }
            let _ = slint::invoke_from_event_loop(move || {
                if ui_weak.upgrade().is_none() {
                    return;
                }
                let st_ui = current_state();
                *st_ui.software_all.borrow_mut() = list.clone();
                let query = st_ui.software_query.borrow().clone();
                apply_software_filter(&st_ui, &query);
            });
        });
    }

    // check-update: opened from the underlined footer version link.
    {
        let st = state.clone();
        ui.on_check_update(move || {
            if st.ui.get_busy() || st.ui.get_update_busy() {
                return;
            }
            *st.pending_update.borrow_mut() = None;
            st.ui.set_update_title("检查更新".into());
            st.ui.set_update_message("正在检查最新版本…".into());
            st.ui.set_update_status("".into());
            st.ui.set_update_action_label("请稍候".into());
            st.ui.set_update_can_install(false);
            st.ui.set_update_busy(true);
            st.ui.set_update_open(true);
            let ui_weak = st.ui.as_weak();
            std::thread::spawn(move || {
                let res = update::check_latest();
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st2 = current_state();
                    st2.ui.set_update_busy(false);
                    match res {
                        Err(e) => {
                            st2.ui.set_update_title("检查更新".into());
                            st2.ui.set_update_message("检查更新失败。".into());
                            st2.ui.set_update_status(e.into());
                            st2.ui.set_update_action_label("完成".into());
                            st2.ui.set_update_can_install(false);
                        }
                        Ok(info) => {
                            if update::is_newer(&info.tag, update::CURRENT_VERSION) {
                                let notes = if info.body.trim().is_empty() {
                                    "（该版本没有提供更新说明，可打开 Release 页面查看。）".to_string()
                                } else {
                                    info.body.trim().to_string()
                                };
                                let msg = format!(
                                    "当前版本：v{}\n最新版本：{}\n\n更新说明\n{}\n\n发布页面：{}",
                                    update::CURRENT_VERSION,
                                    info.tag,
                                    notes,
                                    if info.html_url.is_empty() {
                                        format!("https://github.com/{}/releases", update::UPDATE_REPO)
                                    } else {
                                        info.html_url.clone()
                                    }
                                );
                                st2.ui
                                    .set_update_title(format!("发现新版本 {}", info.tag).into());
                                st2.ui.set_update_message(msg.into());
                                st2.ui.set_update_status(
                                    "点击“立即更新”后会自动下载、校验并完成安装，无需手动操作。".into(),
                                );
                                st2.ui.set_update_action_label("立即更新".into());
                                st2.ui.set_update_can_install(true);
                                *st2.pending_update.borrow_mut() = Some(info);
                            } else {
                                *st2.pending_update.borrow_mut() = None;
                                st2.ui.set_update_title("检查更新".into());
                                st2.ui.set_update_message(
                                    format!(
                                        "当前已是最新版 v{}。\n\n更新渠道：https://github.com/{}/releases",
                                        update::CURRENT_VERSION,
                                        update::UPDATE_REPO
                                    )
                                    .into(),
                                );
                                st2.ui.set_update_status("".into());
                                st2.ui.set_update_action_label("完成".into());
                                st2.ui.set_update_can_install(false);
                            }
                        }
                    }
                });
            });
        });
    }

    // close-update
    {
        let st = state.clone();
        ui.on_close_update(move || {
            if st.ui.get_update_busy() {
                return;
            }
            st.ui.set_update_open(false);
            st.ui.set_update_can_install(false);
            *st.pending_update.borrow_mut() = None;
        });
    }

    // install-update: download, verify, launch silent updater, then let it replace and relaunch us.
    {
        let st = state.clone();
        ui.on_install_update(move || {
            if st.ui.get_busy() || st.ui.get_update_busy() {
                return;
            }
            let Some(info) = st.pending_update.borrow().clone() else {
                return;
            };
            st.ui.set_update_busy(true);
            st.ui.set_update_action_label("正在下载…".into());
            st.ui.set_update_status("正在下载安装包并校验 SHA-256…".into());
            let ui_weak = st.ui.as_weak();
            std::thread::spawn(move || {
                let res = update::download_update(&info);
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st2 = current_state();
                    match res {
                        Err(e) => {
                            st2.ui.set_update_busy(false);
                            st2.ui.set_update_action_label("重试".into());
                            st2.ui.set_update_status(format!("下载更新失败：{}", e).into());
                        }
                        Ok(path) => {
                            st2.ui.set_update_action_label("正在安装…".into());
                            st2.ui
                                .set_update_status("下载完成，正在自动安装更新…".into());
                            let install_dir = std::env::current_exe()
                                .ok()
                                .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                                .unwrap_or_else(std::env::temp_dir);
                            match update::launch_installer(&path, &install_dir) {
                                Err(e) => {
                                    st2.ui.set_update_busy(false);
                                    st2.ui.set_update_action_label("重试".into());
                                    st2.ui
                                        .set_update_status(format!("启动自动更新失败：{}", e).into());
                                }
                                Ok(()) => {
                                    std::process::exit(0);
                                }
                            }
                        }
                    }
                });
            });
        });
    }

    // open-folder
    {
        ui.on_open_folder(move || {
            choose_folder_async("选择要检查占用和路径引用的文件夹", |st, p| {
                if let Some(p) = p {
                    *st.folder_query.borrow_mut() = String::new();
                    st.ui.set_folder_query("".into());
                    st.ui.set_only_migratable(false);
                    start_select(st.clone(), p);
                }
            });
        });
    }

    // scan-drive
    {
        let st = state.clone();
        ui.on_scan_drive(move |drive_s| {
            if st.ui.get_busy() {
                return;
            }
            let drive = clean_path_string(&drive_s);
            st.ui.set_active_drive(drive.clone().into());
            apply_drive_chips(&st.ui);
            st.ui.set_busy_text(format!("正在扫描 {} 的占用情况…", drive).into());
            st.ui.set_busy_inline(true);
            st.ui.set_busy(true);
            st.ui.set_status_text(format!("正在扫描 {}，请稍候…", drive).into());
            let ui_weak = st.ui.as_weak();
            let drive2 = drive.clone();
            std::thread::spawn(move || {
                let res: Result<Vec<RowData>, String> = (|| {
                    let (usages, procs) = enumerate_file_handles()?;
                    let folders = occupied_folders_on_drive(&drive2, &usages, 250);
                    Ok(rows_from_occupied(folders, &procs))
                })();
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st_ui = current_state();
                    let ui = st_ui.ui.clone();
                    ui.set_busy(false);
                    ui.set_busy_inline(false);
                    match res {
                        Ok(rows) => {
                            let n = rows.len();
                            let (can_n, caution_n, blocked_n) = risk_counts(&rows);
                            *st_ui.current_folder.borrow_mut() = None;
                            if st_ui.batch_mode.get() {
                                st_ui.batch_mode.set(false);
                                ui.set_batch_mode(false);
                                st_ui.batch_selected.borrow_mut().clear();
                            }
                            ui.set_target_parent("".into());
                            ui.set_target_final("".into());
                            ui.set_target_space("".into());
                            ui.set_target_ready(false);
                            ui.set_target_error("".into());
                            ui.set_has_selection(false);
                            ui.set_selected_index(-1);
                            st_ui
                                .model
                                .set_vec(rows.into_iter().map(|r| r.into_row()).collect::<Vec<_>>());
                            st_ui.folder_query.borrow_mut().clear();
                            ui.set_folder_query("".into());
                            ui.set_only_migratable(false);
                            reset_pending_size_queue(&st_ui);
                            queue_missing_row_sizes(&st_ui);
                            refresh_batch_ui(&st_ui);
                            let space_text = match disk_space_bytes(&drive2) {
                                Some((free, total)) if total > 0 => format!(
                                    " · 磁盘可用 {} / 共 {}",
                                    format_size(free),
                                    format_size(total)
                                ),
                                _ => String::new(),
                            };
                            if n == 0 {
                                ui.set_left_hint("这个盘暂时没有发现被占用的文件夹；可以换一个盘或点击“打开文件夹”".into());
                                ui.set_status_text(format!("扫描 {} 完成：没有发现被占用的文件夹{}", drive2, space_text).into());
                            } else {
                                ui.set_status_text(format!(
                                    "扫描 {} 完成：{} 个被占用文件夹（可迁移 {}、注意 {}、禁止迁移 {}）{} · 最多显示 250 项",
                                    drive2, n, can_n, caution_n, blocked_n, space_text
                                ).into());
                            }
                        }
                        Err(e) => {
                            ui.set_status_text(format!("扫描失败：{}", e).into());
                            show_result(&st_ui, "扫描失败", &e, false);
                        }
                    }
                });
            });
        });
    }

    // refresh-drives
    {
        let st = state.clone();
        ui.on_refresh_drives(move || {
            if st.ui.get_busy() {
                return;
            }
            apply_drive_chips(&st.ui);
            apply_target_drives(&st);
            st.ui.set_status_text("已刷新磁盘列表与容量".into());
            // A USB drive that was just plugged in can take a moment before Windows
            // finishes mounting the volume; re-check once shortly after so it shows up
            // without needing a second click.
            let st_later = st.clone();
            slint::Timer::single_shot(Duration::from_millis(1500), move || {
                apply_drive_chips(&st_later.ui);
                apply_target_drives(&st_later);
            });
        });
    }

    // select-folder
    {
        let st = state.clone();
        ui.on_select_folder(move |path| {
            start_select(st.clone(), path.to_string());
        });
    }

    // folder-query-changed
    {
        let st = state.clone();
        ui.on_folder_query_changed(move |query| {
            *st.folder_query.borrow_mut() = query.to_string();
            apply_folder_filter(&st);
            let query_empty = st.folder_query.borrow().trim().is_empty();
            let only = st.ui.get_only_migratable();
            if only || !query_empty {
                st.ui.set_status_text(
                    filter_status_text(
                        st.view_model.row_count(),
                        st.model.row_count(),
                        query_empty,
                        only,
                    )
                    .into(),
                );
            }
        });
    }

    // sort-mode-changed
    {
        let st = state.clone();
        ui.on_sort_mode_changed(move |mode| {
            if st.ui.get_busy() {
                return;
            }
            let mode = mode.clamp(0, 2);
            st.sort_mode.set(mode);
            st.ui.set_sort_mode(mode);
            apply_folder_filter(&st);
            let hint = match mode {
                1 => "已按大小从大到小排序；大小还在后台计算，算完会自动排列",
                2 => "已按风险排序：禁止迁移和需要注意的文件夹排在前面",
                _ => "已按名称排序",
            };
            st.ui.set_status_text(hint.into());
        });
    }

    // only-migratable-changed
    {
        let st = state.clone();
        ui.on_only_migratable_changed(move |on| {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_only_migratable(on);
            apply_folder_filter(&st);
            let shown = st.view_model.row_count();
            let total = st.model.row_count();
            let query_empty = st.folder_query.borrow().trim().is_empty();
            let hint = filter_status_text(shown, total, query_empty, on);
            st.ui.set_status_text(hint.into());
        });
    }

    // clear-folder-query
    {
        let st = state.clone();
        ui.on_clear_folder_query(move || {
            st.folder_query.borrow_mut().clear();
            st.ui.set_folder_query("".into());
            apply_folder_filter(&st);
            let only = st.ui.get_only_migratable();
            let total = st.model.row_count();
            let text = if only {
                filter_status_text(st.view_model.row_count(), total, true, true)
            } else {
                format!("已清空搜索，显示全部文件夹（共 {} 个）", total)
            };
            st.ui.set_status_text(text.into());
        });
    }

    // toggle-batch-mode
    {
        let st = state.clone();
        ui.on_toggle_batch_mode(move || {
            if st.ui.get_busy() {
                return;
            }
            let now = !st.batch_mode.get();
            st.batch_mode.set(now);
            *st.current_folder.borrow_mut() = None;
            *st.last_plan.borrow_mut() = None;
            *st.last_batch.borrow_mut() = None;
            st.ui.set_batch_mode(now);
            st.ui.set_has_selection(false);
            st.ui.set_selected_index(-1);
            let parent_now = st.ui.get_target_parent().to_string();
            if now {
                refresh_batch_ui(&st);
                let kept = st.batch_selected.borrow().len();
                st.ui.set_status_text(
                    if kept > 0 {
                        format!(
                            "批量模式：已保留之前勾选的 {} 个文件夹，可继续勾选后在右侧预演",
                            kept
                        )
                    } else {
                        "批量模式：在左侧点击文件夹勾选，选好后在右侧填写目标并点“批量预演”".to_string()
                    }
                    .into(),
                );
            } else {
                st.ui.set_target_final("".into());
                update_single_target(&st, "", &parent_now);
                refresh_batch_ui(&st);
                st.ui
                    .set_status_text("已退出批量模式（已勾选清单会保留）".into());
            }
        });
    }

    // toggle-batch-folder
    {
        let st = state.clone();
        ui.on_toggle_batch_folder(move |path| {
            if !st.batch_mode.get() || st.ui.get_busy() {
                return;
            }
            let p = clean_path_string(path.as_str());
            if p.is_empty() {
                return;
            }
            {
                let mut sel = st.batch_selected.borrow_mut();
                if let Some(pos) = sel.iter().position(|x| same_path(x, &p)) {
                    sel.remove(pos);
                } else {
                    sel.push(p);
                }
            }
            refresh_batch_ui(&st);
        });
    }

    // remove-batch-folder
    {
        let st = state.clone();
        ui.on_remove_batch_folder(move |path| {
            if st.ui.get_busy() {
                return;
            }
            let p = clean_path_string(path.as_str());
            st.batch_selected
                .borrow_mut()
                .retain(|x| !same_path(x, &p));
            refresh_batch_ui(&st);
        });
    }

    // clear-batch
    {
        let st = state.clone();
        ui.on_clear_batch(move || {
            if st.ui.get_busy() {
                return;
            }
            st.batch_selected.borrow_mut().clear();
            refresh_batch_ui(&st);
            st.ui.set_status_text("已清空批量勾选".into());
        });
    }

    // prepare-batch-migration
    {
        let st = state.clone();
        ui.on_prepare_batch_migration(move |parent_s| {
            if st.ui.get_busy() {
                return;
            }
            let folders = st.batch_selected.borrow().clone();
            let parent = clean_path_string(parent_s.as_str());
            if folders.is_empty() || parent.is_empty() {
                show_result(&st, "无法预演", "请先勾选文件夹并选择目标文件夹。", false);
                return;
            }
            let (_, target_ready, target_error) = validate_batch_target(&folders, &parent);
            if !target_ready {
                st.ui.set_target_ready(false);
                st.ui.set_target_error(target_error.clone().into());
                show_result(&st, "无法预演", &target_error, false);
                return;
            }
            st.ui.set_target_ready(true);
            st.ui.set_target_error("".into());
            save_last_target(&parent);
            st.ui.set_confirm_open(false);
            st.ui.set_busy_text("正在批量预演（检查占用与路径引用）…".into());
            st.ui.set_busy_progress(-1);
            st.ui.set_busy(true);
            st.ui.set_status_text(
                format!("正在批量预演 {} 个文件夹 → {}", folders.len(), parent).into(),
            );
            let ui_weak = st.ui.as_weak();
            let parent_for_worker = parent.clone();
            std::thread::spawn(move || {
                let res: Result<Vec<MigrationPlan>, String> = (|| {
                    let (usages, procs) = enumerate_file_handles()?;
                    Ok(preview_batch(&folders, &parent_for_worker, &usages, &procs))
                })();
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st_ui = current_state();
                    let ui = st_ui.ui.clone();
                    ui.set_busy(false);
                    match res {
                        Ok(plans) => {
                            let (lines, note, enabled) = build_batch_plan_lines(&plans, &parent);
                            let confirm_summary = batch_confirm_summary(&plans, &parent);
                            ui.set_confirm_title(
                                if enabled {
                                    "批量迁移预演"
                                } else {
                                    "批量迁移预演（存在阻止项）"
                                }
                                .into(),
                            );
                            ui.set_confirm_summary(shared_strings(&confirm_summary));
                            ui.set_confirm_note(note.into());
                            ui.set_confirm_action_label(
                                if plans.iter().any(|p| !p.occupants.is_empty()) {
                                    "我已关闭相关程序，继续迁移"
                                } else {
                                    "确认批量迁移"
                                }
                                .into(),
                            );
                            ui.set_confirm_enabled(enabled);
                            ui.set_plan_lines(ModelRc::from(Rc::new(VecModel::from(lines))));
                            ui.set_confirm_open(true);
                            ui.set_status_text("批量预演已生成，请查看清单并确认".into());
                            *st_ui.last_batch.borrow_mut() = Some(plans);
                            *st_ui.last_plan.borrow_mut() = None;
                        }
                        Err(e) => {
                            ui.set_status_text(format!("批量预演失败：{}", e).into());
                            show_result(&st_ui, "预演失败", &e, false);
                        }
                    }
                });
            });
        });
    }

    // rescan-folder
    {
        let st = state.clone();
        ui.on_rescan_folder(move || {
            // 先克隆出来再调用 start_select，避免 RefCell 借用仍存活时再次可写借用导致崩溃
            let cur = st.current_folder.borrow().clone();
            if let Some(p) = cur {
                start_select(st.clone(), p);
            }
        });
    }

    // choose-target-folder
    {
        ui.on_choose_target_folder(move || {
            choose_folder_async(
                "选择目标文件夹（原文件夹会放到这个文件夹里面）",
                |st, p| {
                    if let Some(p) = p {
                        st.ui.set_target_parent(p.clone().into());
                        if st.batch_mode.get() {
                            refresh_batch_ui(st);
                        } else {
                            let folder = st.current_folder.borrow().clone().unwrap_or_default();
                            update_single_target(st, &folder, &p);
                        }
                        save_last_target(&p);
                        apply_target_drives(st);
                        st.ui
                            .set_status_text(format!("已选择目标位置：{}", p).into());
                    }
                },
            );
        });
    }

    // pick-target-drive
    {
        let st = state.clone();
        ui.on_pick_target_drive(move |label| {
            if st.ui.get_busy() {
                return;
            }
            let p = clean_path_string(label.as_str());
            if p.is_empty() || !Path::new(&p).is_dir() {
                st.ui
                    .set_status_text(format!("目标盘 {} 当前不可用", p).into());
                return;
            }
            st.ui.set_target_parent(p.clone().into());
            if st.batch_mode.get() {
                refresh_batch_ui(&st);
            } else {
                let folder = st.current_folder.borrow().clone().unwrap_or_default();
                update_single_target(&st, &folder, &p);
                apply_target_drives(&st);
            }
            save_last_target(&p);
            st.ui.set_status_text(
                format!("已选目标盘 {}，可在路径后继续输入子文件夹", p).into(),
            );
        });
    }

    // clear-target
    {
        let st = state.clone();
        ui.on_clear_target(move || {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_target_parent("".into());
            if st.batch_mode.get() {
                refresh_batch_ui(&st);
            } else {
                let folder = st.current_folder.borrow().clone().unwrap_or_default();
                update_single_target(&st, &folder, "");
                apply_target_drives(&st);
            }
            let _ = fs::remove_file(last_target_file());
            st.ui.set_status_text("已清空目标位置".into());
        });
    }

    // target-input-changed
    {
        let st = state.clone();
        ui.on_target_input_changed(move |text| {
            // `text` comes from the two-way bound input; only derive the final path here.
            // Writing target-parent back from inside the edited callback resets the input.
            let parent = text.to_string();
            if st.batch_mode.get() {
                refresh_batch_ui(&st);
                return;
            }
            let folder = st.current_folder.borrow().clone().unwrap_or_default();
            update_single_target(&st, &folder, &parent);
            apply_target_drives(&st);
        });
    }

    // prepare-migration
    {
        let st = state.clone();
        ui.on_prepare_migration(move |folder_s, parent_s| {
            start_preview(
                st.clone(),
                folder_s.to_string(),
                parent_s.to_string(),
                "正在预演迁移（检查占用与路径引用）…",
                "预演已生成，请查看清单并确认",
            );
        });
    }

    // confirm-migration
    {
        let st = state.clone();
        ui.on_confirm_migration(move || {
            if st.ui.get_busy() {
                return;
            }
            let batch_plans = st.last_batch.borrow().clone();
            if let Some(plans) = batch_plans {
                if plans.is_empty() || !plans.iter().all(|p| p.eligible_for_preview) {
                    show_result(&st, "无法迁移", "批量预演存在阻止项，请先处理后再试。", false);
                    return;
                }
                st.ui.set_confirm_open(false);
                st.ui.set_busy_text("正在批量迁移：逐个检查占用并备份引用…".into());
                st.ui.set_busy_progress(0);
                st.ui.set_busy(true);
                st.ui
                    .set_status_text(format!("正在批量迁移 {} 个文件夹…", plans.len()).into());
                let prog: Arc<Mutex<(String, u64, u64)>> =
                    Arc::new(Mutex::new((String::new(), 0, 0)));
                let prog_worker = prog.clone();
                let finished = Arc::new(AtomicBool::new(false));
                start_migration_progress(&st, prog.clone(), finished.clone());
                let ui_weak = st.ui.as_weak();
                let folders: Vec<String> = plans.iter().map(|p| p.old_path.clone()).collect();
                let parent = clean_path_string(&plans[0].target_parent);
                save_last_target(&parent);
                std::thread::spawn(move || {
                    let sink = move |stage: &str, done: u64, total: u64| {
                        if let Ok(mut g) = prog_worker.lock() {
                            g.0 = stage.to_string();
                            g.1 = done;
                            g.2 = total;
                        }
                    };
                    let (done, failed) = execute_batch_with_progress(&folders, &parent, Some(&sink));
                    let _ = slint::invoke_from_event_loop(move || {
                        finished.store(true, Ordering::Relaxed);
                        if ui_weak.upgrade().is_none() {
                            return;
                        }
                        let st_ui = current_state();
                        let ui = st_ui.ui.clone();
                        ui.set_busy_progress(-1);
                        ui.set_busy(false);
                        let mut ok_lines: Vec<String> = Vec::new();
                        let mut changed_total = 0usize;
                        let mut manual_total = 0usize;
                        let mut warn_total = 0usize;
                        let mut last_log = String::new();
                        for r in &done {
                            retarget_row(&st_ui.model, &r.old_path, &r.new_path);
                            ok_lines.push(format!(
                                "• {} → {}",
                                display_name(&r.old_path),
                                r.new_path
                            ));
                            changed_total += r.changed.len();
                            manual_total += r.manual_refs.len();
                            warn_total += r.warnings.len();
                            last_log = r.log_dir.clone();
                        }
                        // Leave batch mode and clear the selection after this run.
                        st_ui.batch_mode.set(false);
                        st_ui.batch_selected.borrow_mut().clear();
                        ui.set_batch_mode(false);
                        ui.set_target_final("".into());
                        queue_missing_row_sizes(&st_ui);
                        refresh_batch_ui(&st_ui);
                        *st_ui.current_folder.borrow_mut() = None;
                        ui.set_selected_index(-1);
                        ui.set_has_selection(false);
                        *st_ui.last_batch.borrow_mut() = None;
                        if !done.is_empty() {
                            ui.set_can_undo(true);
                        }
                        if let Some((bad_folder, err)) = failed {
                            if done.is_empty() {
                                ui.set_status_text(
                                    format!("批量迁移未执行：{}", display_name(&bad_folder)).into(),
                                );
                                show_result(
                                    &st_ui,
                                    "批量迁移未执行",
                                    &format!("{}：{}", bad_folder, err),
                                    false,
                                );
                            } else {
                                let mut msg = format!(
                                    "已完成 {} 个文件夹：\n{}\n\n已自动更新引用 {} 条",
                                    done.len(),
                                    ok_lines.join("\n"),
                                    changed_total
                                );
                                if manual_total > 0 {
                                    msg.push_str(&format!("，另有 {} 条仅提示未修改", manual_total));
                                }
                                msg.push_str(&format!(
                                    "\n\n在 {} 处停止：\n{}\n原因：{}\n\n已完成的 {} 个文件夹可用底部“撤销上次迁移”全部恢复。",
                                    display_name(&bad_folder),
                                    bad_folder,
                                    err,
                                    done.len()
                                ));
                                msg.push_str("\n\n");
                                if !last_log.is_empty() {
                                    msg.push_str(&format!("日志与备份目录：\n{}", last_log));
                                }
                                ui.set_status_text(
                                    format!("批量迁移已在 {} 处停止", display_name(&bad_folder))
                                        .into(),
                                );
                                show_result_with_notice(
                                    &st_ui,
                                    "批量迁移完成一部分",
                                    &msg,
                                    false,
                                );
                                ui.set_result_log_dir(last_log.into());
                                ui.set_result_open_path(parent.into());
                            }
                        } else {
                            let mut msg = format!(
                                "已迁移 {} 个文件夹到：\n{}\n\n{}\n\n已自动更新引用 {} 条",
                                done.len(),
                                parent,
                                ok_lines.join("\n"),
                                changed_total
                            );
                            if manual_total > 0 {
                                msg.push_str(&format!("，另有 {} 条仅提示未修改", manual_total));
                            }
                            if warn_total > 0 {
                                msg.push_str(&format!(
                                    "\n注意：共 {} 条迁移提示，请打开日志查看。",
                                    warn_total
                                ));
                            }
                            if !last_log.is_empty() {
                                msg.push_str(&format!("\n\n日志与备份目录：\n{}", last_log));
                            }
                            msg.push_str("\n可用底部“撤销上次迁移”一次全部恢复。");
                            ui.set_status_text(
                                format!("批量迁移完成：{} 个文件夹", done.len()).into(),
                            );
                            show_result_with_notice(&st_ui, "批量迁移完成", &msg, true);
                            ui.set_result_log_dir(last_log.into());
                            ui.set_result_open_path(parent.into());
                        }
                        apply_drive_chips(&ui);
                        apply_target_drives(&st_ui);
                    });
                });
                return;
            }
            let plan = st.last_plan.borrow().clone();
            let plan = match plan {
                Some(p) if p.eligible_for_preview => p,
                _ => {
                    show_result(&st, "无法迁移", "预演存在阻止项，请先处理后再试。", false);
                    return;
                }
            };
            st.ui.set_confirm_open(false);
            st.ui.set_busy_text("正在迁移：再次检查占用并备份引用…".into());
            st.ui.set_busy_progress(-1);
            st.ui.set_busy(true);
            st.ui.set_status_text(format!("正在迁移：{}", display_name(&plan.old_path)).into());
            // Worker thread writes (stage, done_bytes, total_bytes); a UI timer shows it.
            let prog: Arc<Mutex<(String, u64, u64)>> =
                Arc::new(Mutex::new((String::new(), 0, 0)));
            let prog_worker = prog.clone();
            let finished = Arc::new(AtomicBool::new(false));
            start_migration_progress(&st, prog.clone(), finished.clone());
            let ui_weak = st.ui.as_weak();
            let old = plan.old_path.clone();
            let parent = plan.target_parent.clone();
            save_last_target(&clean_path_string(&parent));
            std::thread::spawn(move || {
                let sink = move |stage: &str, done: u64, total: u64| {
                    if let Ok(mut g) = prog_worker.lock() {
                        g.0 = stage.to_string();
                        g.1 = done;
                        g.2 = total;
                    }
                };
                let res = execute_migration_with_progress(&old, &parent, Some(&sink));
                let _ = slint::invoke_from_event_loop(move || {
                    finished.store(true, Ordering::Relaxed);
                    if let Some(_ui) = ui_weak.upgrade() {
                let st_ui = current_state();
                let ui = st_ui.ui.clone();
                        ui.set_busy_progress(-1);
                        ui.set_busy(false);
                        match res {
                            Ok(receipt) => {
                                let mut changed = receipt.changed.clone();
                                let total_changed = changed.len();
                                if changed.len() > 12 {
                                    changed.truncate(12);
                                    changed.push(format!("……（其余 {} 条见日志）", total_changed - 12));
                                }
                                let mut msg = format!(
                                    "文件夹已迁移到：\n{}\n\n已自动更新引用 {} 条：\n{}",
                                    receipt.new_path,
                                    total_changed,
                                    if changed.is_empty() {
                                        "（无）".to_string()
                                    } else {
                                        changed.join("\n")
                                    }
                                );
                                if !receipt.manual_refs.is_empty() {
                                    msg.push_str(&format!(
                                        "\n\n另有 {} 条仅提示、未自动修改的引用，请打开日志或重新扫描确认。",
                                        receipt.manual_refs.len()
                                    ));
                                }
                                if !receipt.warnings.is_empty() {
                                    msg.push_str(&format!("\n\n注意：{}", receipt.warnings.join("；")));
                                }
                                msg.push_str(&format!("\n\n日志与备份目录：\n{}", receipt.log_dir));
                                msg.push_str("\n可用底部“撤销上次迁移”一键恢复。");
                                ui.set_can_undo(true);
                                retarget_row(&st_ui.model, &receipt.old_path, &receipt.new_path);
                                queue_missing_row_sizes(&st_ui);
                                apply_folder_filter(&st_ui);
                                *st_ui.current_folder.borrow_mut() = Some(receipt.new_path.clone());
                                st_ui.pending_rescan.set(true);
                                ui.set_status_text(format!("迁移完成：{}", receipt.new_path).into());
                                show_result_with_notice(&st_ui, "迁移完成", &msg, true);
                                ui.set_result_log_dir(receipt.log_dir.clone().into());
                                ui.set_result_open_path(receipt.new_path.clone().into());
                                if let Some(pp) = Path::new(&receipt.new_path).parent() {
                                    save_last_target(&path_to_string(pp));
                                }
                                apply_drive_chips(&ui);
                                apply_target_drives(&st_ui);
                            }
                            Err(e) => {
                                ui.set_status_text(format!("迁移未执行：{}", e).into());
                                show_result(&st_ui, "迁移未执行", &e, false);
                            }
                        }
                    }
                });
            });
        });
    }

    // cancel-confirm
    {
        let st = state.clone();
        ui.on_cancel_confirm(move || {
            st.ui.set_confirm_open(false);
            st.ui.set_status_text("已取消预演".into());
            *st.last_plan.borrow_mut() = None;
            *st.last_batch.borrow_mut() = None;
        });
    }

    // undo-last: confirm first so a single misclick can't roll back a migration
    {
        let st = state.clone();
        ui.on_undo_last(move || {
            if st.ui.get_busy() {
                return;
            }
            let pending_items: Vec<_> = latest_undo_group()
                .into_iter()
                .filter(|r| !r.undone)
                .collect();
            if pending_items.is_empty() {
                st.ui.set_can_undo(false);
                show_result(&st, "无法撤销", "没有可撤销的迁移记录。", false);
                return;
            }
            if pending_items.len() == 1 {
                let r = &pending_items[0];
                let text = format!(
                    "会把文件夹从新位置移回原位置：\n{}\n→ {}\n并把当时自动修改的 {} 条引用恢复为原值。\n\n如果新位置有程序占用，或原位置已有同名文件夹，撤销会自动停止，不会强行覆盖。",
                    r.new_path,
                    r.old_path,
                    r.changed.len()
                );
                st.ui.set_undo_text(text.into());
                st.ui.set_undo_open(true);
                return;
            }
            let mut lines = String::new();
            for r in pending_items.iter().rev() {
                lines.push_str(&format!(
                    "{}\n  {} → {}\n",
                    display_name(&r.new_path),
                    r.new_path,
                    r.old_path
                ));
            }
            let changed_sum: usize = pending_items.iter().map(|r| r.changed.len()).sum();
            let text = format!(
                "会把以下 {} 个文件夹从新位置移回原位置：\n{}\n并把当时自动修改的 {} 条引用恢复为原值。\n\n任何一个新位置有程序占用，或原位置已有同名文件夹，撤销会在该项停止，不会强行覆盖；处理后可再次点击“撤销上次迁移”继续。",
                pending_items.len(),
                lines,
                changed_sum
            );
            st.ui.set_undo_text(text.into());
            st.ui.set_undo_open(true);
        });
    }

    // cancel-undo
    {
        let st = state.clone();
        ui.on_cancel_undo(move || {
            st.ui.set_undo_open(false);
            st.ui.set_status_text("已取消撤销".into());
        });
    }

    // confirm-undo
    {
        let st = state.clone();
        ui.on_confirm_undo(move || {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_undo_open(false);
            st.ui.set_busy_text("正在撤销上次迁移…".into());
            st.ui.set_busy(true);
            st.ui.set_status_text("正在撤销上次迁移…".into());
            let ui_weak = st.ui.as_weak();
            // Remember what is about to be restored so the list rows can be updated afterwards.
            let undo_items: Vec<(String, String, String)> = latest_undo_group()
                .into_iter()
                .filter(|r| !r.undone)
                .map(|r| (r.new_path, r.old_path, r.log_dir))
                .collect();
            std::thread::spawn(move || {
                let res = undo_last_migration();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(_ui) = ui_weak.upgrade() {
                        let st_ui = current_state();
                        let ui = st_ui.ui.clone();
                        ui.set_busy(false);
                        match res {
                            Ok(msg) => {
                                for (new_path, old_path, _) in &undo_items {
                                    retarget_row(&st_ui.model, new_path, old_path);
                                }
                                if let Some((_, old_path, _)) = undo_items.first() {
                                    *st_ui.current_folder.borrow_mut() = Some(old_path.clone());
                                }
                                queue_missing_row_sizes(&st_ui);
                                apply_folder_filter(&st_ui);
                                let log_dir = undo_items
                                    .last()
                                    .map(|(_, _, l)| l.clone())
                                    .unwrap_or_default();
                                let restored_path = undo_items
                                    .first()
                                    .map(|(_, o, _)| o.clone())
                                    .unwrap_or_default();
                                ui.set_can_undo(has_pending_undo());
                                ui.set_status_text(msg.clone().into());
                                show_result(&st_ui, "撤销成功", &msg, true);
                                if !log_dir.is_empty() {
                                    ui.set_result_log_dir(log_dir.into());
                                }
                                if !restored_path.is_empty() {
                                    ui.set_result_open_path(restored_path.into());
                                }
                                st_ui.pending_rescan.set(true);
                                apply_drive_chips(&ui);
                                apply_target_drives(&st_ui);
                            }
                            Err(e) => {
                                // A partial batch undo may have restored some folders already.
                                for r in latest_undo_group().into_iter().filter(|r| r.undone) {
                                    retarget_row(&st_ui.model, &r.new_path, &r.old_path);
                                }
                                queue_missing_row_sizes(&st_ui);
                                apply_folder_filter(&st_ui);
                                ui.set_can_undo(has_pending_undo());
                                apply_drive_chips(&ui);
                                apply_target_drives(&st_ui);
                                ui.set_status_text(format!("撤销失败：{}", e).into());
                                show_result(&st_ui, "撤销失败", &e, false);
                            }
                        }
                    }
                });
            });
        });
    }

    // close-result
    {
        let st = state.clone();
        ui.on_close_result(move || {
            st.ui.set_result_open(false);
            if st.pending_rescan.replace(false) {
                // 注意：不能写 `if let Some(f) = st.current_folder.borrow().clone() { start_select(...) }`，
                // if-let 的临时 Ref 会存活到整个分支结束，start_select 里再 borrow_mut 会 panic。
                let folder = st.current_folder.borrow().clone();
                if let Some(folder) = folder {
                    start_select(st.clone(), folder);
                }
            }
        });
    }

    // open-software
    {
        let st = state.clone();
        ui.on_open_software(move || {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_software_query("".into());
            st.software_query.borrow_mut().clear();
            let has_all = !st.software_all.borrow().is_empty();
            if has_all {
                apply_software_filter(&st, "");
            }
            st.ui.set_software_open(true);
            if st.ui.get_software().row_count() == 0 {
                // Background preload hasn't finished yet (or failed): scan now.
                start_software_scan(st.clone());
            }
        });
    }

    // refresh-software
    {
        let st = state.clone();
        ui.on_refresh_software(move || {
            start_software_scan(st.clone());
        });
    }

    // close-software
    {
        let st = state.clone();
        ui.on_close_software(move || {
            st.ui.set_software_open(false);
        });
    }

    // software-query-changed
    {
        let st = state.clone();
        ui.on_software_query_changed(move |query| {
            // `query` comes from the text input; keep it in app state for refresh.
            let text = query.to_string();
            *st.software_query.borrow_mut() = text.clone();
            apply_software_filter(&st, &text);
        });
    }

    // clear-software-query
    {
        let st = state.clone();
        ui.on_clear_software_query(move || {
            st.software_query.borrow_mut().clear();
            st.ui.set_software_query("".into());
            apply_software_filter(&st, "");
        });
    }

    // locate-software
    {
        let st = state.clone();
        ui.on_locate_software(move |dir| {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_software_open(false);
            st.folder_query.borrow_mut().clear();
            st.ui.set_folder_query("".into());
            st.ui.set_only_migratable(false);
            start_select(st.clone(), dir.to_string());
        });
    }

    // export-history
    {
        let st = state.clone();
        ui.on_export_history(move || {
            if st.ui.get_busy() {
                return;
            }
            let query = st.history_query.borrow().clone();
            let items: Vec<migrate::HistoryItem> = st
                .history_all
                .borrow()
                .iter()
                .filter(|h| !h.hidden && history_item_matches(h, &query))
                .cloned()
                .collect();
            if items.is_empty() {
                show_result(&st, "没有可导出的记录", "当前列表没有迁移记录，请先调整搜索条件。", false);
                return;
            }
            match export_history_csv(&items) {
                Ok(path) => {
                    let export_dir = data_dir().join("exports");
                    let msg = format!(
                        "已导出 {} 条迁移记录到：\n{}\n\n文件为 CSV 格式，可直接用 Excel 打开。",
                        items.len(),
                        path.display()
                    );
                    st.ui.set_status_text(format!("已导出 {} 条迁移记录", items.len()).into());
                    show_result(&st, "已导出记录", &msg, true);
                    st.ui.set_result_open_path(path_to_string(&export_dir).into());
                }
                Err(e) => {
                    st.ui.set_status_text(format!("导出失败：{}", e).into());
                    show_result(&st, "导出失败", &e, false);
                }
            }
        });
    }

    // ask-clear-history / cancel-clear-history / confirm-clear-history
    {
        let st = state.clone();
        ui.on_ask_clear_history(move || {
            if st.ui.get_busy() {
                return;
            }
            let count = st
                .history_all
                .borrow()
                .iter()
                .filter(|h| !h.hidden)
                .count();
            if count == 0 {
                return;
            }
            st.ui.set_history_clear_count(count as i32);
            st.ui.set_history_clear_open(true);
        });
    }
    {
        let st = state.clone();
        ui.on_cancel_clear_history(move || {
            st.ui.set_history_clear_open(false);
        });
    }
    {
        let st = state.clone();
        ui.on_confirm_clear_history(move || {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_history_clear_open(false);
            st.ui.set_busy_text("正在从列表隐藏迁移记录…".into());
            st.ui.set_busy(true);
            let ui_weak = st.ui.as_weak();
            std::thread::spawn(move || {
                let res = hide_all_history();
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st_ui = current_state();
                    let ui = st_ui.ui.clone();
                    ui.set_busy(false);
                    match res {
                        Ok(count) => {
                            ui.set_history_show_hidden(false);
                            reload_history(&st_ui);
                            ui.set_status_text(
                                format!("已从列表隐藏 {} 条迁移记录（日志和备份仍保留）", count)
                                    .into(),
                            );
                            show_result(
                                &st_ui,
                                "已从列表隐藏记录",
                                &format!(
                                    "已从列表隐藏 {} 条迁移记录。\n\n日志文件夹、报告、引用备份和“撤销上次迁移”能力都仍然保留，需要时可在数据目录的 logs 文件夹中查找；如需彻底删除请使用“清理数据…”。",
                                    count
                                ),
                                true,
                            );
                        }
                        Err(e) => {
                            ui.set_status_text(format!("隐藏记录失败：{}", e).into());
                            show_result(&st_ui, "隐藏记录失败", &e, false);
                        }
                    }
                });
            });
        });
    }

    // restore-hidden-history
    {
        let st = state.clone();
        ui.on_restore_hidden_history(move || {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_busy_text("正在恢复已隐藏的迁移记录…".into());
            st.ui.set_busy(true);
            let ui_weak = st.ui.as_weak();
            std::thread::spawn(move || {
                let res = restore_hidden_history();
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st_ui = current_state();
                    let ui = st_ui.ui.clone();
                    ui.set_busy(false);
                    match res {
                        Ok(count) => {
                            if hidden_history_count() == 0 {
                                ui.set_history_show_hidden(false);
                            }
                            reload_history(&st_ui);
                            refresh_data_dir_info(&st_ui);
                            if count > 0 {
                                ui.set_status_text(
                                    format!("已恢复显示 {} 条迁移记录", count).into(),
                                );
                                show_result(
                                    &st_ui,
                                    "已恢复隐藏记录",
                                    &format!(
                                        "已恢复显示 {} 条迁移记录。\n\n日志与备份原本就未删除，现在它们重新出现在迁移记录列表中。",
                                        count
                                    ),
                                    true,
                                );
                            } else {
                                ui.set_status_text("没有需要恢复的隐藏记录".into());
                            }
                        }
                        Err(e) => {
                            ui.set_status_text(format!("恢复隐藏记录失败：{}", e).into());
                            show_result(&st_ui, "恢复隐藏记录失败", &e, false);
                        }
                    }
                });
            });
        });
    }

    // toggle-history-hidden / restore-hidden-item
    {
        let st = state.clone();
        ui.on_toggle_history_hidden(move || {
            let next = !st.ui.get_history_show_hidden();
            st.ui.set_history_show_hidden(next);
            apply_history_filter(&st);
        });
    }
    {
        let st = state.clone();
        ui.on_restore_hidden_item(move |log_dir| {
            if st.ui.get_busy() {
                return;
            }
            match restore_hidden_item(log_dir.as_str()) {
                Ok(true) => {
                    if hidden_history_count() == 0 {
                        st.ui.set_history_show_hidden(false);
                    }
                    reload_history(&st);
                    refresh_data_dir_info(&st);
                    st.ui
                        .set_status_text("已恢复显示该条迁移记录".into());
                }
                Ok(false) => {
                    reload_history(&st);
                    st.ui
                        .set_status_text("这条记录已显示在列表中".into());
                }
                Err(e) => {
                    st.ui
                        .set_status_text(format!("恢复记录失败：{}", e).into());
                    show_result(&st, "恢复隐藏记录失败", &e, false);
                }
            }
        });
    }

    // ask-clear-data / cancel-clear-data / confirm-clear-data
    {
        let st = state.clone();
        ui.on_ask_clear_data(move || {
            if st.ui.get_busy() {
                return;
            }
            refresh_data_dir_info(&st);
            st.ui.set_history_clear_data_open(true);
        });
    }
    {
        let st = state.clone();
        ui.on_cancel_clear_data(move || {
            st.ui.set_history_clear_data_open(false);
        });
    }
    {
        let st = state.clone();
        ui.on_confirm_clear_data(move || {
            start_clear_user_data(st.clone());
        });
    }
    {
        let st = state.clone();
        ui.on_retry_clear_data(move || {
            if st.ui.get_busy() {
                return;
            }
            st.ui.set_result_open(false);
            start_clear_user_data(st.clone());
        });
    }

    // open-history
    {
        let st = state.clone();
        ui.on_open_history(move || {
            if st.ui.get_busy() {
                return;
            }
            st.history_query.borrow_mut().clear();
            st.ui.set_history_query("".into());
            st.ui.set_history_show_hidden(false);
            reload_history(&st);
            refresh_data_dir_info(&st);
            st.ui.set_history_open(true);
        });
    }

    // open-data-dir
    {
        ui.on_open_data_dir(move || {
            let dir = data_dir();
            let _ = fs::create_dir_all(&dir);
            reveal_in_explorer(&path_to_string(&dir));
        });
    }

    // close-history
    {
        let st = state.clone();
        ui.on_close_history(move || {
            st.ui.set_history_open(false);
        });
    }

    // history-query-changed
    {
        let st = state.clone();
        ui.on_history_query_changed(move |query| {
            *st.history_query.borrow_mut() = query.to_string();
            apply_history_filter(&st);
        });
    }

    // clear-history-query
    {
        let st = state.clone();
        ui.on_clear_history_query(move || {
            st.history_query.borrow_mut().clear();
            st.ui.set_history_query("".into());
            apply_history_filter(&st);
        });
    }

    // reveal-log
    {
        ui.on_reveal_log(move |path| {
            reveal_in_explorer(path.as_str());
        });
    }

    // copy-log-path
    {
        let st = state.clone();
        ui.on_copy_log_path(move |path| {
            let p = clean_path_string(path.as_str());
            if p.is_empty() {
                return;
            }
            match copy_to_clipboard(&p) {
                Ok(()) => {
                    set_copy_feedback(&st, "已复制日志路径".into(), 2);
                    st.ui.set_status_text("已复制日志路径".into());
                }
                Err(e) => {
                    let msg = format!("复制失败：{}", e);
                    set_copy_feedback(&st, msg.clone(), 3);
                    st.ui.set_status_text(msg.into());
                }
            }
        });
    }

    // open-path: open the migrated/restored folder from the result dialog or history row
    {
        ui.on_open_path(move |path| {
            let p = clean_path_string(path.as_str());
            if p.is_empty() {
                return;
            }
            if !Path::new(&p).is_dir() {
                let st = current_state();
                show_result(
                    &st,
                    "位置不存在",
                    &format!("这个文件夹现在不存在，可能已被移动、改名或删除：\n\n{}", p),
                    false,
                );
                return;
            }
            reveal_in_explorer(&p);
        });
    }

    // open-report: open report.txt of that migration with the default text editor
    {
        ui.on_open_report(move |path| {
            let p = report_file(path.as_str());
            if !p.is_file() {
                return;
            }
            let _ = std::process::Command::new("notepad.exe").arg(&p).spawn();
        });
    }

    // remove-history: hide this entry from the list (files and backups stay on disk)
    {
        let st = state.clone();
        ui.on_remove_history(move |path| {
            let log_dir = path.to_string();
            if log_dir.is_empty() {
                return;
            }
            match hide_history_item(&log_dir) {
                Ok(()) => {
                    reload_history(&st);
                    st.ui
                        .set_status_text("已从列表移除该条迁移记录（日志与备份仍保留在磁盘上）".into());
                }
                Err(e) => {
                    show_result(&st, "移除失败", &e, false);
                }
            }
        });
    }

    // repair-history-references: re-scan old-path references for that receipt and fix them
    {
        let st = state.clone();
        ui.on_repair_history_references(move |path| {
            if st.ui.get_busy() {
                return;
            }
            let log_dir = path.to_string();
            if log_dir.is_empty() {
                return;
            }
            st.ui.set_busy_text("正在检查并修复仍指向原位置的引用…".into());
            st.ui.set_busy(true);
            st.ui.set_status_text("正在修复引用，请稍候…".into());
            let ui_weak = st.ui.as_weak();
            std::thread::spawn(move || {
                let res = repair_references(&log_dir);
                let _ = slint::invoke_from_event_loop(move || {
                    if ui_weak.upgrade().is_none() {
                        return;
                    }
                    let st_ui = current_state();
                    let ui = st_ui.ui.clone();
                    ui.set_busy(false);
                    match res {
                        Ok(msg) => {
                            reload_history(&st_ui);
                            if msg.starts_with("没有") {
                                ui.set_status_text("没有需要修复的引用".into());
                                show_result(&st_ui, "无需修复", &msg, true);
                            } else {
                                ui.set_status_text("引用已修复".into());
                                show_result(&st_ui, "引用已修复", &msg, true);
                            }
                        }
                        Err(e) => {
                            ui.set_status_text(format!("修复引用失败：{}", e).into());
                            show_result(&st_ui, "修复引用失败", &e, false);
                        }
                    }
                });
            });
        });
    }

    // drop-on-right
    {
        ui.on_drop_on_right(move |folder_s| {
            let st = current_state();
            if st.ui.get_busy() {
                return;
            }
            let folder = clean_path_string(&folder_s);
            if !Path::new(&folder).is_dir() {
                show_result(&st, "无法打开", "拖入的路径不存在或不是文件夹。", false);
                return;
            }
            let parent = st.ui.get_target_parent().to_string();
            if parent.is_empty() {
                let folder2 = folder.clone();
                choose_folder_async(
                    "选择迁移目标文件夹（原文件夹会放到这个文件夹里面）",
                    move |st, p| match p {
                        Some(parent) => {
                            st.ui.set_target_parent(parent.clone().into());
                            save_last_target(&parent);
                            st.ui
                                .set_status_text(format!("已选择目标位置：{}", parent).into());
                            proceed_drop(st, folder2, parent);
                        }
                        None => {
                            st.ui
                                .set_status_text("已取消拖拽迁移：未选择目标位置".into());
                        }
                    },
                );
                return;
            }
            proceed_drop(&st, folder, parent);
        });
    }

    let _ = state;
    ui.run().expect("UI 运行失败");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_history(
        timestamp: &str,
        old_path: &str,
        new_path: &str,
        undone: bool,
        cross_volume: bool,
    ) -> migrate::HistoryItem {
        migrate::HistoryItem {
            timestamp: timestamp.to_string(),
            old_path: old_path.to_string(),
            new_path: new_path.to_string(),
            changed_count: 1,
            manual_count: 0,
            undone,
            cross_volume,
            log_dir: String::new(),
            hidden: false,
        }
    }

    #[test]
    fn history_time_text_handles_new_old_and_invalid_stamps() {
        assert_eq!(
            history_time_text("20261230-001000-123"),
            "2026-12-30 00:10:00"
        );
        assert_eq!(history_time_text("20261230-001000"), "2026-12-30 00:10:00");
        assert_eq!(history_time_text("not-a-time"), "not-a-time");
    }

    #[test]
    fn history_item_matches_filters_by_time_path_status_and_direction() {
        let root = std::env::temp_dir().join(format!(
            "fma_hist_match_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let existing = root.join("exists");
        fs::create_dir_all(&existing).expect("create temp dir");
        let existing_s = existing.display().to_string();
        let missing_s = root.join("missing").display().to_string();

        let undone = sample_history(
            "20261230-000000-000",
            &existing_s,
            &missing_s,
            true,
            false,
        );
        let lost = sample_history(
            "20261230-001000-000",
            &missing_s,
            &root.join("gone").display().to_string(),
            false,
            true,
        );

        assert!(history_item_matches(&undone, ""));
        assert!(history_item_matches(&undone, "   "));
        assert!(history_item_matches(&undone, "已撤销"));
        assert!(history_item_matches(&undone, "位置存在"));
        assert!(history_item_matches(&undone, "同盘"));
        assert!(history_item_matches(&undone, "2026-12-30 00:00"));
        assert!(!history_item_matches(&undone, "位置不存在"));
        assert!(!history_item_matches(&undone, "已执行"));

        assert!(history_item_matches(&lost, "已执行"));
        assert!(history_item_matches(&lost, "位置不存在"));
        assert!(history_item_matches(&lost, "已丢失"));
        assert!(history_item_matches(&lost, "跨盘"));
        assert!(history_item_matches(&lost, "跨盘 已丢失"));
        assert!(history_item_matches(
            &lost,
            &format!("001000 {}", root.join("gone").display())
        ));
        assert!(!history_item_matches(&lost, "跨盘 已撤销"));
        assert!(history_item_matches(&lost, "001000-000"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn history_csv_escapes_quotes_commas_and_uses_current_location() {
        let item = migrate::HistoryItem {
            timestamp: "20261230-123456-789".to_string(),
            old_path: "D:\\A, \"引用\" 文件夹".to_string(),
            new_path: "C:\\目标\\子目录".to_string(),
            changed_count: 3,
            manual_count: 2,
            undone: true,
            cross_volume: true,
            log_dir: "C:\\logs\\run".to_string(),
            hidden: false,
        };
        let csv = build_history_csv(&[item]);
        assert!(csv.starts_with('\u{feff}'));
        let lines: Vec<&str> = csv.trim_start_matches('\u{feff}').lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("时间,状态,原位置,当前位置"));
        assert!(lines[1].starts_with("\"2026-12-30 12:34:56\",\"已撤销\""));
        assert!(lines[1].contains("\"D:\\A, \"\"引用\"\" 文件夹\""));
        // Undone records show the restored original path as the current location.
        assert!(lines[1].contains("\"已撤销\",\"D:\\A, \"\"引用\"\" 文件夹\",\"D:\\A, \"\"引用\"\" 文件夹\""));
        assert!(lines[1].ends_with("\"跨盘\",\"C:\\logs\\run\""));
    }

    #[test]
    fn drive_chip_formats_free_space_and_used_ratio() {
        let one_gb = 1024u64 * 1024 * 1024;
        let chip = drive_chip_from_space("C:\\", Some((25 * one_gb, 100 * one_gb)), true);
        assert_eq!(chip.label, "C:\\");
        assert_eq!(chip.free_text, "余 25.00 GB");
        assert!((chip.used_ratio - 0.75).abs() < 0.001);
        assert!(chip.selected);

        let unknown = drive_chip_from_space("Z:\\", None, false);
        assert_eq!(unknown.free_text, "容量未知");
        assert_eq!(unknown.used_ratio, 0.0);
        assert!(!unknown.selected);

        let clamped = drive_chip_from_space("D:\\", Some((200 * one_gb, 100 * one_gb)), false);
        assert!((clamped.used_ratio - 0.0).abs() < 0.001);
        assert_eq!(clamped.free_text, "余 100.00 GB");
        assert!(drive_is_active("C:\\", "C:\\"));
        assert!(drive_is_active("C:\\", "c:\\Users\\Pinsiyan"));
        assert!(!drive_is_active("C:\\", "D:\\"));
        assert!(!drive_is_active("C:\\", ""));
    }

    #[test]
    fn confirm_summary_states_paths_size_mode_and_refs() {
        let one_mb = 1024u64 * 1024;
        let ref_item = |auto: bool| RefItem {
            kind: "快捷方式".into(),
            source: "test.lnk".into(),
            snippet: "C:\\Old".into(),
            auto,
            meta: Default::default(),
        };
        let plan = MigrationPlan {
            old_path: "C:\\Old".into(),
            target_parent: "D:\\".into(),
            new_path: "D:\\Old".into(),
            stats: util::DirStats {
                bytes: 10 * one_mb,
                files: 12,
                dirs: 3,
                ..Default::default()
            },
            cross_volume: true,
            auto_refs: vec![ref_item(true), ref_item(true)],
            manual_refs: vec![ref_item(false)],
            ..Default::default()
        };
        let lines = single_confirm_summary(&plan);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("C:\\Old") && lines[0].contains("D:\\Old"));
        assert!(lines[1].contains("10.0 MB") && lines[1].contains("12 个文件"));
        assert!(lines[1].contains("跨盘"));
        assert!(lines[2].contains("2 条引用") && lines[2].contains("1 条仅提示"));

        let batch = batch_confirm_summary(
            &[
                plan.clone(),
                MigrationPlan {
                    old_path: "C:\\Same".into(),
                    new_path: "C:\\Target\\Same".into(),
                    cross_volume: false,
                    ..plan
                },
            ],
            "C:\\Target",
        );
        assert_eq!(batch.len(), 3);
        assert!(batch[0].contains("共 2 个文件夹"));
        assert!(batch[1].contains("其中 1 个跨盘") && batch[1].contains("1 个同盘"));
    }

    #[test]
    fn repair_references_rejects_bad_or_undone_history() {
        let root = std::env::temp_dir().join(format!("fma_repair_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let root_s = root.display().to_string();
        assert!(migrate::repair_references(&root_s).unwrap_err().contains("凭据"));

        let new_dir = root.join("moved");
        fs::create_dir_all(&new_dir).unwrap();
        let receipt = |undone: bool| {
            format!(
                r#"{{"timestamp":"20261230-000000-000","old_path":"{}","new_path":"{}","cross_volume":true,"changed":[],"manual_refs":[],"file_backups":[],"registry_backups":[],"log_dir":"{}","warnings":[],"undone":{}}}"#,
                root.join("old").display().to_string().replace('\\', "\\\\"),
                new_dir.display().to_string().replace('\\', "\\\\"),
                root_s.replace('\\', "\\\\"),
                undone
            )
        };
        fs::write(root.join("receipt.json"), receipt(true)).unwrap();
        assert!(migrate::repair_references(&root_s)
            .unwrap_err()
            .contains("已经撤销"));

        fs::write(root.join("receipt.json"), receipt(false)).unwrap();
        let _ = fs::remove_dir_all(&new_dir);
        assert!(migrate::repair_references(&root_s)
            .unwrap_err()
            .contains("现位置不存在"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_sort_orders_by_name_size_and_risk() {
        let row = |name: &str, kind: i32| FolderRow {
            path: format!("C:\\{}", name).into(),
            name: name.into(),
            size_text: "".into(),
            status_text: "".into(),
            badge: "".into(),
            badge_kind: kind,
            occupied: false,
            checked: false,
        };
        let mut rows = vec![
            row("beta", 0),
            row("alpha", 2),
            row("gamma", 1),
            row("delta", 0),
        ];
        let mut sizes: HashMap<String, Option<u64>> = HashMap::new();
        sizes.insert(size_key("C:\\beta"), Some(500));
        sizes.insert(size_key("C:\\alpha"), Some(100));
        sizes.insert(size_key("C:\\gamma"), None);

        sort_folder_rows(&mut rows, 0, &sizes);
        let names: Vec<String> = rows.iter().map(|r| r.name.to_string()).collect();
        assert_eq!(names, vec!["alpha", "beta", "delta", "gamma"]);

        sort_folder_rows(&mut rows, 1, &sizes);
        let names: Vec<String> = rows.iter().map(|r| r.name.to_string()).collect();
        assert_eq!(names, vec!["beta", "alpha", "delta", "gamma"]);

        sort_folder_rows(&mut rows, 2, &sizes);
        let names: Vec<String> = rows.iter().map(|r| r.name.to_string()).collect();
        assert_eq!(names, vec!["alpha", "gamma", "beta", "delta"]);
    }

    #[test]
    fn folder_visibility_filters_only_migratable_and_query() {
        let row = |name: &str, kind: i32| FolderRow {
            path: format!("C:\\{}", name).into(),
            name: name.into(),
            size_text: "".into(),
            status_text: "".into(),
            badge: "".into(),
            badge_kind: kind,
            occupied: false,
            checked: false,
        };
        let normal = row("Normal", 0);
        let caution = row("Caution", 1);
        let blocked = row("Blocked", 2);
        assert!(folder_row_visible(&normal, "", true));
        assert!(!folder_row_visible(&caution, "", true));
        assert!(!folder_row_visible(&blocked, "", true));
        assert!(folder_row_visible(&caution, "", false));
        assert!(!folder_row_visible(&blocked, "block", true));
        assert!(folder_row_visible(&blocked, "block", false));
        assert!(!folder_row_visible(&normal, "zzzz", true));
        assert!(folder_row_visible(&normal, "norm", true));
    }

    #[test]
    fn filter_status_text_uses_current_counts_for_search_and_filter() {
        assert_eq!(
            filter_status_text(8, 24, true, true),
            "仅显示可直接迁移的文件夹：8 个（共 24 个）"
        );
        assert_eq!(
            filter_status_text(0, 24, false, true),
            "仅显示可直接迁移的文件夹：当前找到 0 个（共 24 个）"
        );
        assert_eq!(filter_status_text(2, 24, false, false), "搜索：当前找到 2 个（共 24 个）");
        assert_eq!(filter_status_text(24, 24, true, false), "已显示全部文件夹（共 24 个）");
    }

    #[test]
    fn risk_counts_summarizes_scan_rows() {
        let row = |kind: i32| RowData {
            path: "C:\\x".into(),
            name: "x".into(),
            size_text: "".into(),
            status_text: "".into(),
            badge: "".into(),
            badge_kind: kind,
            occupied: true,
            checked: false,
        };
        let rows = vec![row(0), row(0), row(1), row(2), row(2), row(2)];
        assert_eq!(risk_counts(&rows), (2, 1, 3));
        assert_eq!(risk_counts(&[]), (0, 0, 0));
    }

    #[test]
    fn window_size_parsing_and_clamping() {
        assert_eq!(parse_window_size("1400x900"), Some((1400.0, 900.0)));
        assert_eq!(parse_window_size(" 1300 x 850 \n"), Some((1300.0, 850.0)));
        assert_eq!(parse_window_size("1300,860"), Some((1300.0, 860.0)));
        assert_eq!(parse_window_size("200x100"), Some((MIN_WIN_W, MIN_WIN_H)));
        assert_eq!(parse_window_size("9999x9999"), Some((MAX_WIN_W, MAX_WIN_H)));
        assert_eq!(parse_window_size("abc"), None);
        assert_eq!(parse_window_size("1200"), None);
        assert_eq!(parse_window_size("1200x0"), None);
        assert_eq!(normalize_window_size(f32::NAN, 800.0), (DEFAULT_WIN_W, DEFAULT_WIN_H));
    }
}
