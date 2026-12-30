use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use serde::Serialize;

use crate::util::{clean_path_string, display_name, is_under, os_string_from_wide};

type HANDLE = isize;
type NTSTATUS = i32;
const STATUS_INFO_LENGTH_MISMATCH: NTSTATUS = 0xC000_0004u32 as i32;
const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
const PROCESS_DUP_HANDLE: u32 = 0x0040;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const DUPLICATE_SAME_ACCESS: u32 = 0x0000_0002;
const FILE_TYPE_DISK: u32 = 1;
const INVALID_HANDLE_VALUE: HANDLE = -1;

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemHandleEntryInfoEx {
    object: *mut c_void,
    unique_process_id: usize,
    handle_value: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

#[repr(C)]
struct SystemHandleInformationExHeader {
    number_of_handles: usize,
    reserved: usize,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        system_information_class: u32,
        system_information: *mut c_void,
        system_information_length: u32,
        return_length: *mut u32,
    ) -> NTSTATUS;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> HANDLE;
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: HANDLE,
    ) -> HANDLE;
    fn CloseHandle(handle: HANDLE) -> i32;
    fn DuplicateHandle(
        source_process_handle: HANDLE,
        source_handle: HANDLE,
        target_process_handle: HANDLE,
        target_handle: *mut HANDLE,
        desired_access: u32,
        inherit_handle: i32,
        options: u32,
    ) -> i32;
    fn GetCurrentProcess() -> HANDLE;
    fn GetFileType(handle: HANDLE) -> u32;
    fn GetFinalPathNameByHandleW(
        file: HANDLE,
        file_path: *mut u16,
        file_path_length: u32,
        flags: u32,
    ) -> u32;
    fn QueryFullProcessImageNameW(
        process: HANDLE,
        flags: u32,
        exe_name: *mut u16,
        size: *mut u32,
    ) -> i32;
}

#[derive(Clone, Debug, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub exe: String,
}

#[derive(Clone, Debug)]
pub struct FileHandleUsage {
    pub pid: u32,
    pub path: String,
}

fn query_system_handles() -> Result<Vec<SystemHandleEntryInfoEx>, String> {
    let mut len: u32 = 1 << 20;
    for _ in 0..8 {
        let mut buf: Vec<u8> = vec![0u8; len as usize];
        let mut ret_len: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_EXTENDED_HANDLE_INFORMATION,
                buf.as_mut_ptr() as *mut c_void,
                len,
                &mut ret_len,
            )
        };
        if status == 0 {
            let header = unsafe {
                std::ptr::read_unaligned(buf.as_ptr() as *const SystemHandleInformationExHeader)
            };
            let count = header.number_of_handles.min(2_000_000);
            let header_size = std::mem::size_of::<SystemHandleInformationExHeader>();
            let entry_size = std::mem::size_of::<SystemHandleEntryInfoEx>();
            let max_count = (buf.len().saturating_sub(header_size)) / entry_size;
            let count = count.min(max_count);
            let mut out = Vec::with_capacity(count);
            let base = buf.as_ptr();
            for i in 0..count {
                let p = unsafe { base.add(header_size + i * entry_size) };
                let e = unsafe { std::ptr::read_unaligned(p as *const SystemHandleEntryInfoEx) };
                out.push(e);
            }
            return Ok(out);
        }
        if status == STATUS_INFO_LENGTH_MISMATCH {
            len = ret_len.max(len.saturating_mul(2)).min(256 * 1024 * 1024);
            continue;
        }
        return Err(format!(
            "NtQuerySystemInformation 失败: 0x{:08X}",
            status as u32
        ));
    }
    Err("枚举系统句柄失败：缓冲区不足".into())
}

/// Find the object_type_index that corresponds to File objects by opening a
/// known temp file and looking up its handle in the system handle table.
fn detect_file_type_index() -> Option<u16> {
    let path =
        crate::util::data_dir().join(format!("_handle_type_probe_{}.tmp", std::process::id()));
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0x4000_0000, // GENERIC_WRITE
            7,           // FILE_SHARE_READ | WRITE | DELETE
            std::ptr::null_mut(),
            2,    // CREATE_ALWAYS
            0x80, // FILE_ATTRIBUTE_NORMAL
            0,
        )
    };
    if h == 0 || h == INVALID_HANDLE_VALUE {
        return None;
    }
    let my_pid = std::process::id() as usize;
    let mut found = None;
    if let Ok(entries) = query_system_handles() {
        for e in entries {
            if e.unique_process_id == my_pid && e.handle_value == h as usize {
                found = Some(e.object_type_index);
                break;
            }
        }
    }
    unsafe {
        CloseHandle(h);
    }
    let _ = std::fs::remove_file(&path);
    found
}

fn query_process_image(handle: HANDLE) -> String {
    let mut buf = vec![0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) };
    if ok != 0 {
        let s = os_string_from_wide(buf);
        clean_path_string(&s)
    } else {
        String::new()
    }
}

fn query_handle_path(handle: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 520];
    let mut ret =
        unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, 0) };
    if ret == 0 {
        return None;
    }
    if ret as usize >= buf.len() {
        buf.resize(ret as usize + 1, 0);
        ret = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, 0) };
        if ret == 0 {
            return None;
        }
    }
    let s = String::from_utf16_lossy(&buf[..ret as usize]);
    let s = clean_path_string(&s);
    if s.len() < 3 {
        return None;
    }
    let b = s.as_bytes();
    if !(b[0].is_ascii_alphabetic() && b[1] == b':') && !s.starts_with(r"\\") {
        return None;
    }
    Some(s)
}

pub fn enumerate_file_handles() -> Result<(Vec<FileHandleUsage>, HashMap<u32, ProcessInfo>), String>
{
    let entries = query_system_handles()?;
    let mut processes: HashMap<u32, ProcessInfo> = HashMap::new();
    let mut opened: HashMap<u32, HANDLE> = HashMap::new();
    let mut usages: Vec<FileHandleUsage> = Vec::new();
    let current = unsafe { GetCurrentProcess() };
    let my_pid = std::process::id();

    let file_type_index = detect_file_type_index()
        .ok_or_else(|| "无法识别系统文件对象类型，已停止句柄扫描以避免卡死".to_string())?;

    for e in &entries {
        if e.object_type_index != file_type_index {
            continue;
        }
        let pid = e.unique_process_id as u32;
        if pid == 0 || pid == 4 || pid == my_pid {
            continue;
        }
        if pid > 0xFFFF_FF00 {
            continue;
        }
        let proc_handle = if let Some(&h) = opened.get(&pid) {
            h
        } else {
            let access = PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION;
            let h = unsafe { OpenProcess(access, 0, pid) };
            if h == 0 || h == INVALID_HANDLE_VALUE {
                opened.insert(pid, 0);
                0
            } else {
                let exe = query_process_image(h);
                let name = if exe.is_empty() {
                    format!("PID {}", pid)
                } else {
                    display_name(&exe)
                };
                processes.insert(pid, ProcessInfo { pid, name, exe });
                opened.insert(pid, h);
                h
            }
        };
        if proc_handle == 0 {
            continue;
        }
        let source_handle = e.handle_value as HANDLE;
        let mut dup: HANDLE = 0;
        let ok = unsafe {
            DuplicateHandle(
                proc_handle,
                source_handle,
                current,
                &mut dup,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 || dup == 0 {
            continue;
        }
        // Only query disk handles. Calling GetFinalPathNameByHandleW on pipes or
        // devices (e.g. IPC handles) can block indefinitely.
        let ft = unsafe { GetFileType(dup) };
        if ft != FILE_TYPE_DISK {
            unsafe {
                CloseHandle(dup);
            }
            continue;
        }
        if let Some(path) = query_handle_path(dup) {
            usages.push(FileHandleUsage { pid, path });
        }
        unsafe {
            CloseHandle(dup);
        }
    }

    for (_, h) in opened {
        if h != 0 {
            unsafe {
                CloseHandle(h);
            }
        }
    }
    Ok((usages, processes))
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct OccupantInfo {
    pub name: String,
    pub pid: u32,
    pub exe: String,
    pub detail: String,
}

pub fn occupants_for_folder(
    folder: &str,
    usages: &[FileHandleUsage],
    processes: &HashMap<u32, ProcessInfo>,
) -> Vec<OccupantInfo> {
    let folder_clean = clean_path_string(folder);
    let mut map: HashMap<u32, (OccupantInfo, Vec<String>, usize)> = HashMap::new();
    for u in usages {
        if is_under(&u.path, &folder_clean) {
            let p = processes.get(&u.pid).cloned().unwrap_or(ProcessInfo {
                pid: u.pid,
                name: format!("PID {}", u.pid),
                exe: String::new(),
            });
            let entry = map.entry(u.pid).or_insert_with(|| {
                (
                    OccupantInfo {
                        name: p.name.clone(),
                        pid: p.pid,
                        exe: p.exe.clone(),
                        detail: String::new(),
                    },
                    Vec::new(),
                    0,
                )
            });
            entry.2 += 1;
            if entry.1.len() < 3 && !entry.1.contains(&u.path) {
                entry.1.push(u.path.clone());
            }
        }
    }
    let mut out: Vec<OccupantInfo> = map
        .into_values()
        .map(|(mut o, samples, count)| {
            let mut d = format!("共占用 {} 个文件/句柄", count);
            if !samples.is_empty() {
                d.push_str("；例如: ");
                d.push_str(&samples.join(" ; "));
            }
            if o.name.eq_ignore_ascii_case("explorer.exe") {
                d.push_str("。资源管理器正打开着这个文件夹：关闭对应的资源管理器窗口或切换到别的文件夹即可释放，无需结束进程");
            }
            o.detail = d;
            o
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Group occupied file paths by their containing directory, for drive-wide scan.
#[derive(Clone)]
pub struct OccupiedFolder {
    pub path: String,
    pub pids: HashSet<u32>,
    pub handle_count: usize,
    pub sample_files: Vec<String>,
}

pub fn occupied_folders_on_drive(
    drive_root: &str,
    usages: &[FileHandleUsage],
    limit: usize,
) -> Vec<OccupiedFolder> {
    let prefix = if drive_root.ends_with('\\') {
        drive_root.to_lowercase()
    } else {
        format!("{}\\", drive_root.to_lowercase())
    };
    let mut map: HashMap<String, OccupiedFolder> = HashMap::new();
    for u in usages {
        let low = u.path.to_lowercase();
        if !low.starts_with(&prefix) {
            continue;
        }
        // Skip pagefile/registry internals and System Volume Information
        if low.contains(r"\$recycle.bin") || low.contains(r"\system volume information") {
            continue;
        }
        let dir = Path::new(&u.path)
            .parent()
            .map(|p| clean_path_string(&p.to_string_lossy()))
            .unwrap_or_else(|| clean_path_string(&u.path));
        if dir.is_empty() || dir.eq_ignore_ascii_case(drive_root) {
            continue;
        }
        let entry = map
            .entry(dir.to_lowercase())
            .or_insert_with(|| OccupiedFolder {
                path: dir.clone(),
                pids: HashSet::new(),
                handle_count: 0,
                sample_files: Vec::new(),
            });
        entry.pids.insert(u.pid);
        entry.handle_count += 1;
        if entry.sample_files.len() < 1 && !entry.sample_files.contains(&u.path) {
            entry.sample_files.push(u.path.clone());
        }
    }
    let mut list: Vec<OccupiedFolder> = map.into_values().collect();
    // Prefer non-critical, movable-looking folders and those with more distinct processes.
    list.sort_by(|a, b| {
        let ra = crate::util::risk_info(&a.path).0;
        let rb = crate::util::risk_info(&b.path).0;
        let a_locked = ra >= 2;
        let b_locked = rb >= 2;
        a_locked
            .cmp(&b_locked)
            .then_with(|| b.pids.len().cmp(&a.pids.len()))
            .then_with(|| b.handle_count.cmp(&a.handle_count))
            .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
    });
    list.truncate(limit);
    list
}
