use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Local;

pub fn timestamp_string() -> String {
    Local::now().format("%Y%m%d-%H%M%S-%3f").to_string()
}

pub fn now_text() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("FolderMigrationAssistant");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn strip_verbatim_prefix(p: &str) -> String {
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p.to_string()
    }
}

pub fn clean_path_string(p: &str) -> String {
    let mut s = strip_verbatim_prefix(p.trim());
    while s.len() > 3 && (s.ends_with('\\') || s.ends_with('/')) {
        s.pop();
    }
    if s.len() == 2 && s.ends_with(':') {
        s.push('\\');
    }
    s
}

pub fn path_key(p: &str) -> String {
    clean_path_string(p).to_lowercase()
}

pub fn same_path(a: &str, b: &str) -> bool {
    path_key(a) == path_key(b)
}

pub fn is_under(child: &str, parent: &str) -> bool {
    let c = path_key(child);
    let p = path_key(parent);
    if c == p {
        return true;
    }
    let prefix = if p.ends_with('\\') {
        p
    } else {
        format!("{}\\", p)
    };
    c.starts_with(&prefix)
}

pub fn is_drive_root(p: &str) -> bool {
    let s = clean_path_string(p);
    let b = s.as_bytes();
    (b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        || (b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

pub fn drive_letter(p: &str) -> Option<char> {
    let s = clean_path_string(p);
    let mut chars = s.chars();
    let c = chars.next()?;
    if chars.next() == Some(':') && c.is_ascii_alphabetic() {
        Some(c.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn user_home() -> String {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(|s| clean_path_string(&s))
        .unwrap_or_else(|_| r"C:\Users".to_string())
}

/// Returns Some((title, note)) when the folder is locked by the safety policy.
/// Level: 0 normal, 1 warning, 2 danger/locked.
pub fn risk_info(p: &str) -> (i32, String, String) {
    let s = clean_path_string(p);
    let low = s.to_lowercase();
    if is_drive_root(&s) {
        return (
            2,
            "不可迁移：磁盘根目录".into(),
            "磁盘根目录属于系统核心位置，本工具只允许查看，禁止移动。".into(),
        );
    }
    let home = user_home().to_lowercase();
    let user_tree = vec![
        format!(r"{}\appdata", home),
        format!(r"{}\appdata\local", home),
        format!(r"{}\appdata\roaming", home),
        format!(r"{}\appdata\locallow", home),
    ];
    let user_exact = vec![
        home.clone(),
        format!(r"{}\desktop", home),
        format!(r"{}\documents", home),
        format!(r"{}\downloads", home),
        format!(r"{}\pictures", home),
        format!(r"{}\music", home),
        format!(r"{}\videos", home),
        format!(r"{}\onedrive", home),
        format!(r"{}\contacts", home),
        format!(r"{}\favorites", home),
        format!(r"{}\links", home),
        format!(r"{}\saved games", home),
        format!(r"{}\searches", home),
    ];

    let drive = drive_letter(&s).unwrap_or('c');
    let dl = format!("{}:", drive);
    let critical_trees = vec![
        format!(r"{}\windows", dl),
        format!(r"{}\program files", dl),
        format!(r"{}\program files (x86)", dl),
        format!(r"{}\programdata", dl),
        format!(r"{}\system volume information", dl),
        format!(r"{}\$recycle.bin", dl),
        format!(r"{}\recovery", dl),
        format!(r"{}\boot", dl),
        format!(r"{}\windows.old", dl),
        format!(r"{}\perflogs", dl),
    ];
    let critical_exact = vec![
        format!(r"{}\users", dl),
        format!(r"{}\documents and settings", dl),
        format!(r"{}\config.msi", dl),
    ];

    for c in critical_trees.iter().chain(user_tree.iter()) {
        let c = c.to_lowercase();
        if is_under(&low, &c) {
            let title = if !home.is_empty() && c.starts_with(&home) && c != home {
                "不可迁移：用户核心目录"
            } else {
                "不可迁移：系统关键目录"
            };
            return (
                2,
                title.into(),
                "系统关键目录或用户核心目录一旦移动可能导致系统、驱动或软件异常，本工具只允许查看，禁止移动。".into(),
            );
        }
    }
    for c in critical_exact.iter().chain(user_exact.iter()) {
        let cl = c.to_lowercase();
        if low == cl {
            let title = if user_exact.contains(c) {
                "不可迁移：系统已知文件夹或用户核心目录"
            } else {
                "不可迁移：系统关键目录"
            };
            return (
                2,
                title.into(),
                "该目录是系统或用户核心目录，本工具只允许查看，禁止移动。".into(),
            );
        }
    }

    if let Some((note, _names)) = crate::software::installed_conflict(&s) {
        return (2, "不可迁移：已安装软件目录".into(), note);
    }

    // Warn for shallow folders directly under a drive root.
    if let Some(parent) = Path::new(&s).parent() {
        if is_drive_root(&path_to_string(parent)) {
            return (
                1,
                "位于磁盘根目录".into(),
                "该文件夹直接位于磁盘根目录，迁移前请确认没有服务、驱动或其他程序依赖它。".into(),
            );
        }
    }
    (
        0,
        "可以迁移（仍需预演与确认）".into(),
        "未发现系统关键目录限制。迁移前会再次检查占用，并只修改能够确认的完整路径引用。".into(),
    )
}

/// Blocks choosing a destination that sits inside a critical system directory
/// or inside an installed software directory (moving things into Program Files etc.).
pub fn target_parent_block_reason(target: &str) -> Option<String> {
    let s = clean_path_string(target);
    if s.is_empty() {
        return None;
    }
    let dl = format!("{}:", drive_letter(&s).unwrap_or('c'));
    let critical_trees = [
        format!(r"{}\windows", dl),
        format!(r"{}\program files", dl),
        format!(r"{}\program files (x86)", dl),
        format!(r"{}\programdata", dl),
        format!(r"{}\system volume information", dl),
        format!(r"{}\$recycle.bin", dl),
        format!(r"{}\recovery", dl),
        format!(r"{}\boot", dl),
        format!(r"{}\windows.old", dl),
    ];
    for c in critical_trees.iter() {
        if is_under(&s, c) {
            return Some(format!(
                "目标位置位于系统关键目录内（{}），请换一个普通文件夹",
                s
            ));
        }
    }
    if let Some(name) = crate::software::installed_dir_conflict(&s) {
        return Some(format!(
            "目标位置位于已安装软件目录内（{}），请换一个普通文件夹",
            name
        ));
    }
    None
}

/// Opens a folder (or selects a file) in File Explorer.
pub fn reveal_in_explorer(path: &str) {
    let p = clean_path_string(path);
    if p.is_empty() || !Path::new(&p).exists() {
        return;
    }
    let _ = Command::new("explorer.exe").arg(&p).spawn();
}

#[cfg(windows)]
mod clipboard_win {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const CF_UNICODETEXT: u32 = 13;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: Handle) -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, mem: Handle) -> Handle;
        fn CloseClipboard() -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
        fn GlobalLock(mem: Handle) -> *mut c_void;
        fn GlobalUnlock(mem: Handle) -> i32;
        fn GlobalFree(mem: Handle) -> Handle;
    }

    pub fn copy_text(text: &str) -> Result<(), String> {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        let mut opened = false;
        for _ in 0..5 {
            let ok = unsafe { OpenClipboard(std::ptr::null_mut()) };
            if ok != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            return Err("无法打开剪贴板".into());
        }
        let result = (|| -> Result<(), String> {
            let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
            if mem.is_null() {
                return Err("无法分配剪贴板内存".into());
            }
            let ptr = unsafe { GlobalLock(mem) } as *mut u16;
            if ptr.is_null() {
                unsafe { GlobalFree(mem) };
                return Err("无法写入剪贴板".into());
            }
            unsafe {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(mem);
                EmptyClipboard();
                let stored = SetClipboardData(CF_UNICODETEXT, mem);
                if stored.is_null() {
                    GlobalFree(mem);
                    return Err("无法写入剪贴板".into());
                }
            }
            Ok(())
        })();
        unsafe { CloseClipboard() };
        result
    }
}

/// Copies UTF-8 text to the Windows clipboard.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        clipboard_win::copy_text(text)
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err("无法写入剪贴板".into())
    }
}

#[derive(Clone, Debug, Default)]
pub struct DirStats {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub symlinks: u64,
    pub errors: u64,
}

pub fn dir_stats(root: &Path) -> Result<DirStats, String> {
    let meta = fs::symlink_metadata(root).map_err(|e| format!("无法读取文件夹: {}", e))?;
    if !meta.is_dir() {
        return Err("所选路径不是文件夹".into());
    }
    if meta.file_type().is_symlink() {
        return Err("不支持符号链接/联接文件夹".into());
    }
    let mut stats = DirStats::default();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => {
                stats.errors += 1;
                continue;
            }
        };
        for entry in rd.flatten() {
            // Use the metadata that comes with the directory enumeration:
            // opening every file again (symlink_metadata on a path) is very slow on Windows.
            let md = match entry.metadata() {
                Ok(m) => m,
                Err(_) => {
                    stats.errors += 1;
                    continue;
                }
            };
            let ft = md.file_type();
            if ft.is_symlink() {
                stats.symlinks += 1;
                continue;
            }
            if ft.is_dir() {
                stats.dirs += 1;
                stack.push(entry.path());
            } else if ft.is_file() {
                stats.files += 1;
                stats.bytes = stats.bytes.saturating_add(md.len());
            }
        }
    }
    Ok(stats)
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn display_name(p: &str) -> String {
    let s = clean_path_string(p);
    Path::new(&s)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| s.clone())
}

pub fn path_to_string(p: &Path) -> String {
    clean_path_string(&p.to_string_lossy())
}

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s).encode_wide().chain(Some(0)).collect()
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        lpDirectoryName: *const u16,
        lpFreeBytesAvailableToCaller: *mut u64,
        lpTotalNumberOfBytes: *mut u64,
        lpTotalNumberOfFreeBytes: *mut u64,
    ) -> i32;
}

/// Human-readable kind for a drive root such as `D:\`.
pub fn drive_kind_text(root: &str) -> &'static str {
    let w = wide(root);
    match unsafe { GetDriveTypeW(w.as_ptr()) } {
        2 => "可移动磁盘",
        3 => "本地磁盘",
        _ => "磁盘",
    }
}

pub fn list_drives() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{}:\\", letter);
        let w = wide(&root);
        let ty = unsafe { GetDriveTypeW(w.as_ptr()) };
        // 2 removable, 3 fixed, 4 remote, 5 cdrom, 6 ramdisk
        if matches!(ty, 2 | 3) {
            if Path::new(&root).exists() {
                out.push(root);
            }
        }
    }
    out
}

/// Returns `(free_to_caller, total_bytes)` for the drive containing `path`.
pub fn disk_space_bytes(path: &str) -> Option<(u64, u64)> {
    let root = match drive_letter(path) {
        Some(c) => format!("{}:\\", c.to_ascii_uppercase()),
        None => return None,
    };
    let w = wide(&root);
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            w.as_ptr(),
            &mut avail,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 && total > 0 {
        Some((avail, total))
    } else {
        None
    }
}

pub fn free_space_bytes(path: &str) -> Option<u64> {
    disk_space_bytes(path).map(|(avail, _)| avail)
}

pub fn encode_ps_script(script: &str) -> String {
    // Write to a temp .ps1 file with UTF-8 BOM so Windows PowerShell 5.1 reads Chinese correctly.
    let path = std::env::temp_dir().join(format!(
        "fma_script_{}_{}.ps1",
        std::process::id(),
        Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    fs::write(&path, bytes).ok();
    path_to_string(&path)
}

pub fn os_string_from_wide(mut v: Vec<u16>) -> String {
    while v.last() == Some(&0) {
        v.pop();
    }
    OsString::from_wide(&v).to_string_lossy().to_string()
}

/// Case-insensitive (ASCII) boundary-aware path replacement in text.
/// Replaces old path, forward-slash variant, and JSON-escaped backslash variant.
pub fn replace_path_in_text(text: &str, old: &str, new: &str) -> (String, usize) {
    let old = clean_path_string(old);
    let new = clean_path_string(new);
    let mut variants: Vec<(String, String)> = Vec::new();
    if old.contains('\\') {
        variants.push((old.clone(), new.clone()));
        variants.push((old.replace('\\', "/"), new.replace('\\', "/")));
        let esc_old = old.replace('\\', r"\\");
        let esc_new = new.replace('\\', r"\\");
        if esc_old != old {
            variants.push((esc_old, esc_new));
        }
    } else {
        variants.push((old.clone(), new.clone()));
    }
    let mut result = text.to_string();
    let mut total = 0usize;
    for (o, n) in variants {
        let (out, cnt) = replace_variant_ci(&result, &o, &n);
        result = out;
        total += cnt;
    }
    (result, total)
}

fn bytes_match_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.len() == needle.len()
        && hay
            .iter()
            .zip(needle.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
}

fn is_path_char_boundary(b: u8) -> bool {
    // Reject alphanumeric, underscore, hyphen, colon; allow path separators, quotes, whitespace, brackets, commas, semicolon, equals.
    !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':')
}

/// Finds the first occurrence of a full path reference (Windows backslash, slash,
/// or JSON-escaped double backslash form) that is not part of a longer name.
pub fn first_path_match(text: &str, path: &str) -> Option<(usize, usize)> {
    let path = clean_path_string(path);
    if path.is_empty() {
        return None;
    }
    let mut variants = vec![path.clone()];
    if path.contains('\\') {
        let slash = path.replace('\\', "/");
        if slash != path {
            variants.push(slash);
        }
        let escaped = path.replace('\\', r"\\");
        if escaped != path {
            variants.push(escaped);
        }
    }
    let tb = text.as_bytes();
    for v in variants {
        let vb = v.as_bytes();
        if vb.len() > tb.len() {
            continue;
        }
        let mut i = 0usize;
        while i + vb.len() <= tb.len() {
            if bytes_match_ci(&tb[i..i + vb.len()], vb) {
                let prev_ok = i == 0 || is_path_char_boundary(tb[i - 1]);
                let next_pos = i + vb.len();
                let next_ok = next_pos >= tb.len() || is_path_char_boundary(tb[next_pos]);
                if prev_ok && next_ok {
                    return Some((i, next_pos));
                }
            }
            i += 1;
        }
    }
    None
}

fn replace_variant_ci(text: &str, old: &str, new: &str) -> (String, usize) {
    if old.is_empty() {
        return (text.to_string(), 0);
    }
    let tb = text.as_bytes();
    let ob = old.as_bytes();
    let nb = new.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(tb.len() + 16);
    let mut i = 0usize;
    let mut count = 0usize;
    while i < tb.len() {
        if i + ob.len() <= tb.len() && bytes_match_ci(&tb[i..i + ob.len()], ob) {
            let prev_ok = if i == 0 {
                true
            } else {
                is_path_char_boundary(tb[i - 1])
            };
            let next_pos = i + ob.len();
            let next_ok = if next_pos >= tb.len() {
                true
            } else {
                is_path_char_boundary(tb[next_pos])
            };
            if prev_ok && next_ok {
                out.extend_from_slice(nb);
                i = next_pos;
                count += 1;
                continue;
            }
        }
        out.push(tb[i]);
        i += 1;
    }
    if count == 0 {
        (text.to_string(), 0)
    } else {
        (String::from_utf8_lossy(&out).to_string(), count)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Gbk,
}

#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        multi_byte: *const u8,
        cb_multi_byte: i32,
        wide_char: *mut u16,
        cch_wide_char: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        code_page: u32,
        flags: u32,
        wide_char: *const u16,
        cch_wide_char: i32,
        multi_byte: *mut u8,
        cb_multi_byte: i32,
        default_char: *const u8,
        used_default_char: *mut i32,
    ) -> i32;
}

fn cp936_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    let len = i32::try_from(bytes.len()).ok()?;
    let needed = unsafe { MultiByteToWideChar(936, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0) };
    if needed <= 0 {
        return None;
    }
    let mut buf = vec![0u16; needed as usize];
    let n = unsafe {
        MultiByteToWideChar(936, 0, bytes.as_ptr(), len, buf.as_mut_ptr(), needed)
    };
    if n != needed {
        return None;
    }
    let text = String::from_utf16(&buf).ok()?;
    // Only accept when decoding + re-encoding reproduces the exact original bytes.
    if cp936_bytes(&text)? != bytes {
        return None;
    }
    Some(text)
}

fn cp936_bytes(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = i32::try_from(units.len()).ok()?;
    let needed = unsafe {
        WideCharToMultiByte(
            936,
            0,
            units.as_ptr(),
            len,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if needed <= 0 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    let n = unsafe {
        WideCharToMultiByte(
            936,
            0,
            units.as_ptr(),
            len,
            buf.as_mut_ptr(),
            needed,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if n != needed {
        return None;
    }
    Some(buf)
}

/// Decodes a human-editable text config file. Supports UTF-8 (with or without BOM),
/// UTF-16 LE/BE with BOM, and GBK/ANSI (code page 936) used by legacy Chinese Windows apps.
pub fn decode_text(bytes: &[u8]) -> Option<(TextEncoding, String)> {
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) || bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return None;
    }
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        if (bytes.len() - 2) % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units).ok().map(|s| (TextEncoding::Utf16Le, s));
    }
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        if (bytes.len() - 2) % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units).ok().map(|s| (TextEncoding::Utf16Be, s));
    }
    if bytes.iter().take(4096).any(|&b| b == 0) {
        return None;
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Some((TextEncoding::Utf8, s.to_string()));
    }
    if let Some(s) = cp936_text(bytes) {
        if s.chars().all(|c| c == '\t' || c == '\n' || c == '\r' || !c.is_control()) {
            return Some((TextEncoding::Gbk, s));
        }
    }
    None
}

pub fn encode_text(enc: TextEncoding, text: &str) -> Option<Vec<u8>> {
    match enc {
        TextEncoding::Utf8 => Some(text.as_bytes().to_vec()),
        TextEncoding::Utf16Le => {
            let mut out = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            Some(out)
        }
        TextEncoding::Utf16Be => {
            let mut out = vec![0xFE, 0xFF];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            Some(out)
        }
        TextEncoding::Gbk => {
            let bytes = cp936_bytes(text)?;
            if cp936_text(&bytes).as_deref() == Some(text) {
                Some(bytes)
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_path_requires_boundaries() {
        let text = r"C:\AppData\keep;C:\App\file;C:\App";
        let (out, count) = replace_path_in_text(text, r"C:\App", r"D:\Moved\App");
        assert_eq!(count, 2);
        assert!(out.contains(r"C:\AppData\keep"));
        assert!(out.contains(r"D:\Moved\App\file"));
        assert!(out.ends_with(r"D:\Moved\App"));
    }

    #[test]
    fn replace_path_handles_json_escaped_backslashes() {
        let text = r#"{"path":"C:\\Tools\\Demo","other":"C:\\Tools\\Demo2"}"#;
        let (out, count) = replace_path_in_text(text, r"C:\Tools\Demo", r"D:\Apps\Demo");
        assert_eq!(count, 1);
        assert!(out.contains(r#""path":"D:\\Apps\\Demo""#));
        assert!(out.contains(r#""other":"C:\\Tools\\Demo2""#));
    }

    #[test]
    fn snippet_matches_case_insensitively() {
        let text = "prefix = \"d:/apps/demo/tool.exe\"\nother = 1";
        let snippet = crate::refs::snippet_if_contains(text, r"D:\Apps\Demo").expect("snippet");
        assert!(snippet.contains("d:/apps/demo"));
    }

    #[test]
    fn risk_locks_system_dirs_but_not_desktop_children() {
        let home = user_home();
        let (lvl, _, _) = risk_info(&format!(r"{}\Desktop\SomeFolder", home));
        assert_eq!(lvl, 0);
        let (lvl, _, _) = risk_info(&format!(r"{}\Desktop", home));
        assert_eq!(lvl, 2);
        let (lvl, _, _) = risk_info(r"C:\Windows\System32");
        assert_eq!(lvl, 2);
    }

    #[test]
    fn text_codec_preserves_utf16_bom_and_unicode() {
        let sample = "路径=D:\\资料\\演示\r\nname=测试";
        let le = encode_text(TextEncoding::Utf16Le, sample).unwrap();
        assert_eq!(&le[..2], &[0xFF, 0xFE]);
        let (enc, decoded) = decode_text(&le).unwrap();
        assert_eq!(enc, TextEncoding::Utf16Le);
        assert_eq!(decoded, sample);
        let be = encode_text(TextEncoding::Utf16Be, sample).unwrap();
        assert_eq!(&be[..2], &[0xFE, 0xFF]);
        let (enc, decoded) = decode_text(&be).unwrap();
        assert_eq!(enc, TextEncoding::Utf16Be);
        assert_eq!(decoded, sample);
        assert!(decode_text(&[0xFF, 0xFE, 0x41]).is_none());
        assert!(decode_text(&[0xFF, 0xFE, 0x00, 0x00, 0x41, 0x00]).is_none());
    }

    #[test]
    fn text_codec_roundtrips_gbk_and_rejects_unrepresentable_chars() {
        let gbk: [u8; 20] = [
            0xC2, 0xB7, 0xBE, 0xB6, 0x3D, 0x44, 0x3A, 0x5C, 0xD7, 0xCA, 0xC1, 0xCF, 0x5C, 0xB2,
            0xE2, 0xCA, 0xD4, 0x0D, 0x0A, 0x00,
        ];
        let gbk = &gbk[..19];
        let (enc, decoded) = decode_text(gbk).unwrap();
        assert_eq!(enc, TextEncoding::Gbk);
        assert_eq!(decoded, "路径=D:\\资料\\测试\r\n");
        assert_eq!(encode_text(TextEncoding::Gbk, &decoded).unwrap(), gbk);
        assert!(encode_text(TextEncoding::Gbk, "表情😀").is_none());
    }

    #[test]
    fn target_blocks_system_dirs_but_allows_desktop_children() {
        let home = user_home();
        assert!(target_parent_block_reason(r"C:\Program Files\SomeApp").is_some());
        assert!(target_parent_block_reason(r"C:\Program Files (x86)").is_some());
        assert!(target_parent_block_reason(r"C:\Windows\Temp").is_some());
        assert!(target_parent_block_reason(r"C:\ProgramData\Foo").is_some());
        assert!(target_parent_block_reason(&format!(r"{}\Desktop\Target", home)).is_none());
        assert!(target_parent_block_reason(r"D:\SomeFolder").is_none());
    }
}
