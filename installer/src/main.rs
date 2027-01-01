#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use slint::ComponentHandle;

slint::include_modules!();

const ZH_EXE: &[u8] = include_bytes!("../../dist/zh/Folder Migration Assistant.exe");
const EN_EXE: &[u8] = include_bytes!("../../dist/en/Folder Migration Assistant.exe");
const ICON_ICO: &[u8] = include_bytes!("../../assets/icon.ico");

const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\FolderMigrationAssistant";
const APP_KEY: &str = r"HKCU\Software\FolderMigrationAssistant";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn msg(en: bool, zh: &str, en_s: &str) -> String {
    if en { en_s.to_string() } else { zh.to_string() }
}

fn sep(en: bool) -> &'static str {
    if en { ": " } else { "：" }
}

fn full_stop(en: bool) -> &'static str {
    if en { "." } else { "。" }
}

fn lang_id_prefers_english(langid: u16) -> bool {
    // Primary language ID 0x04 covers all Chinese variants (zh-CN, zh-TW, zh-HK...).
    (langid & 0x03ff) != 0x04
}

#[cfg(windows)]
fn system_ui_language_id() -> u16 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    unsafe { GetUserDefaultUILanguage() }
}

#[cfg(not(windows))]
fn system_ui_language_id() -> u16 {
    0x0409
}

fn system_prefers_english() -> bool {
    lang_id_prefers_english(system_ui_language_id())
}

fn hidden(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn default_install_dir() -> PathBuf {
    if let Ok(local) = env::var("LOCALAPPDATA") {
        PathBuf::from(local)
            .join("Programs")
            .join("Folder Migration Assistant")
    } else {
        PathBuf::from(r"C:\Program Files\Folder Migration Assistant")
    }
}

fn normalize_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.len() > 3 {
        trimmed.trim_end_matches('\\').to_string()
    } else {
        trimmed.to_string()
    }
}

fn run_powershell(script: &str) -> Result<String, String> {
    let full_script = format!(
        "$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()\n{}",
        script
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &full_script,
    ]);
    hidden(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(if err.is_empty() { stdout } else { err });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn reg_add(key: &str, name: &str, kind: &str, data: &str) -> Result<(), String> {
    let mut cmd = Command::new("reg.exe");
    cmd.args(["add", key, "/v", name, "/t", kind, "/d", data, "/f"]);
    hidden(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "{} {}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn reg_delete_tree(key: &str) {
    let mut cmd = Command::new("reg.exe");
    cmd.args(["delete", key, "/f"]);
    hidden(&mut cmd);
    let _ = cmd.output();
}

fn reg_query(key: &str, name: &str) -> Option<String> {
    let mut cmd = Command::new("reg.exe");
    cmd.args(["query", key, "/v", name]);
    hidden(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(name) {
            let mut parts = trimmed.split_whitespace();
            let _ = parts.next();
            let _ = parts.next(); // REG_SZ
            let rest: Vec<&str> = parts.collect();
            if !rest.is_empty() {
                return Some(rest.join(" "));
            }
        }
    }
    None
}

fn create_shortcuts(exe: &Path, dir: &Path, desktop: bool, en: bool) -> Result<(), String> {
    let exe_s = ps_quote(&exe.to_string_lossy());
    let dir_s = ps_quote(&dir.to_string_lossy());
    let icon_s = ps_quote(&format!("{},0", exe.to_string_lossy()));
    let mut script = String::from(
        "$ErrorActionPreference = 'Stop'\n\
         $ws = New-Object -ComObject WScript.Shell\n",
    );
    if desktop {
        script.push_str(&format!(
            "$p = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Folder Migration Assistant.lnk'\n\
             $s = $ws.CreateShortcut($p)\n\
             $s.TargetPath = {exe}\n\
             $s.WorkingDirectory = {dir}\n\
             $s.IconLocation = {icon}\n\
             $s.Description = 'Folder Migration Assistant'\n\
             $s.Save()\n",
            exe = exe_s,
            dir = dir_s,
            icon = icon_s
        ));
    }
    script.push_str(&format!(
        "$folder = Join-Path ([Environment]::GetFolderPath('Programs')) 'Folder Migration Assistant'\n\
         if (-not (Test-Path -LiteralPath $folder)) {{ New-Item -ItemType Directory -Path $folder | Out-Null }}\n\
         $p = Join-Path $folder 'Folder Migration Assistant.lnk'\n\
         $s = $ws.CreateShortcut($p)\n\
         $s.TargetPath = {exe}\n\
         $s.WorkingDirectory = {dir}\n\
         $s.IconLocation = {icon}\n\
         $s.Description = 'Folder Migration Assistant'\n\
         $s.Save()\n",
        exe = exe_s,
        dir = dir_s,
        icon = icon_s
    ));
    run_powershell(&script).map_err(|e| {
        format!(
            "{} {}",
            msg(en, "创建快捷方式失败：", "Failed to create shortcuts: "),
            e
        )
    })?;
    Ok(())
}

fn remove_shortcuts(en: bool) -> Result<(), String> {
    let script = "\
$ErrorActionPreference = 'SilentlyContinue'\n\
$p = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Folder Migration Assistant.lnk'\n\
if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force }\n\
$folder = Join-Path ([Environment]::GetFolderPath('Programs')) 'Folder Migration Assistant'\n\
if (Test-Path -LiteralPath $folder) { Remove-Item -LiteralPath $folder -Recurse -Force }\n";
    run_powershell(script).map(|_| ()).map_err(|e| {
        format!(
            "{} {}",
            msg(en, "删除快捷方式失败：", "Failed to remove shortcuts: "),
            e
        )
    })
}

fn set_status(weak: Option<&slint::Weak<SetupWindow>>, text: String, progress: f32) {
    let Some(weak) = weak else { return };
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_text(text.into());
            ui.set_progress(progress);
        }
    });
}

fn do_install(
    dir: &Path,
    en: bool,
    desktop: bool,
    weak: Option<&slint::Weak<SetupWindow>>,
) -> Result<(), String> {
    set_status(
        weak,
        msg(en, "正在创建安装目录…", "Creating installation folder…"),
        0.1,
    );
    fs::create_dir_all(dir).map_err(|e| {
        format!(
            "{} {}{}{}",
            msg(en, "无法创建安装目录", "Cannot create installation folder"),
            dir.display(),
            sep(en),
            e
        )
    })?;

    set_status(
        weak,
        msg(en, "正在复制程序文件…", "Copying program files…"),
        0.3,
    );
    let exe_path = dir.join("Folder Migration Assistant.exe");
    let payload: &[u8] = if en { EN_EXE } else { ZH_EXE };
    fs::write(&exe_path, payload).map_err(|e| {
        format!(
            "{} {}{}{}",
            msg(en, "无法写入程序文件", "Cannot write program file"),
            exe_path.display(),
            sep(en),
            e
        )
    })?;
    if !exe_path.is_file() || fs::metadata(&exe_path).map(|m| m.len()).unwrap_or(0) != payload.len() as u64 {
        return Err(msg(en, "程序文件复制后校验失败。", "Program file verification failed after copying.").to_string());
    }
    let icon_path = dir.join("icon.ico");
    fs::write(&icon_path, ICON_ICO).map_err(|e| {
        format!(
            "{} {}{}{}",
            msg(en, "无法写入图标文件", "Cannot write icon file"),
            icon_path.display(),
            sep(en),
            e
        )
    })?;

    set_status(
        weak,
        msg(en, "正在准备卸载程序…", "Preparing uninstaller…"),
        0.5,
    );
    let setup_exe = env::current_exe().map_err(|e| e.to_string())?;
    let uninst_path = dir.join("Uninstall.exe");
    let same = setup_exe
        .canonicalize()
        .ok()
        .zip(uninst_path.canonicalize().ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    if !same {
        fs::copy(&setup_exe, &uninst_path).map_err(|e| {
            format!(
                "{} {}{}{}",
                msg(en, "无法创建卸载程序", "Cannot create uninstaller"),
                uninst_path.display(),
                sep(en),
                e
            )
        })?;
    }

    set_status(
        weak,
        msg(en, "正在创建快捷方式…", "Creating shortcuts…"),
        0.7,
    );
    create_shortcuts(&exe_path, dir, desktop, en)?;

    set_status(
        weak,
        msg(en, "正在写入安装信息…", "Registering installation…"),
        0.85,
    );
    let dir_text = dir.to_string_lossy().to_string();
    let uninst_cmd = format!("\"{}\" --uninstall", uninst_path.display());
    reg_add(UNINSTALL_KEY, "DisplayName", "REG_SZ", "Folder Migration Assistant")?;
    reg_add(UNINSTALL_KEY, "DisplayVersion", "REG_SZ", "0.2.0")?;
    reg_add(UNINSTALL_KEY, "InstallLocation", "REG_SZ", &dir_text)?;
    reg_add(UNINSTALL_KEY, "DisplayIcon", "REG_SZ", &format!("{},0", exe_path.display()))?;
    reg_add(UNINSTALL_KEY, "UninstallString", "REG_SZ", &uninst_cmd)?;
    reg_add(UNINSTALL_KEY, "NoModify", "REG_DWORD", "1")?;
    reg_add(UNINSTALL_KEY, "NoRepair", "REG_DWORD", "1")?;
    reg_add(APP_KEY, "InstallLanguage", "REG_SZ", if en { "en" } else { "zh" })?;
    reg_add(APP_KEY, "InstallDir", "REG_SZ", &dir_text)?;

    set_status(weak, msg(en, "安装完成", "Installation complete"), 1.0);
    Ok(())
}

fn do_uninstall(dir: &Path, en: bool, weak: Option<&slint::Weak<SetupWindow>>) -> Result<(), String> {
    set_status(weak, msg(en, "正在移除快捷方式…", "Removing shortcuts…"), 0.25);
    remove_shortcuts(en)?;
    set_status(weak, msg(en, "正在清理安装信息…", "Removing installation records…"), 0.5);
    reg_delete_tree(UNINSTALL_KEY);
    reg_delete_tree(APP_KEY);
    set_status(weak, msg(en, "正在删除程序文件…", "Deleting program files…"), 0.75);
    if dir.exists() {
        if let Err(e) = fs::remove_dir_all(dir) {
            // File Explorer can keep the open folder itself locked even after all
            // contents are gone. If the folder is empty now, finish the uninstall
            // and clean up the empty shell in the background once it is released.
            let empty = fs::read_dir(dir)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false);
            if empty {
                schedule_dir_delete(dir);
            } else {
                return Err(format!(
                    "{} {}{}{}{} {}",
                    msg(en, "无法删除安装目录", "Cannot delete installation folder"),
                    dir.display(),
                    sep(en),
                    e,
                    full_stop(en),
                    msg(
                        en,
                        "请先关闭正在运行的 Folder Migration Assistant 和打开该目录的资源管理器窗口，然后重试。",
                        "Close Folder Migration Assistant and any File Explorer window open in that folder, then try again."
                    )
                ));
            }
        }
    }
    set_status(weak, msg(en, "卸载完成", "Uninstall complete"), 1.0);
    Ok(())
}

fn schedule_dir_delete(dir: &Path) {
    let q = dir.display().to_string().replace('\'', "''");
    let script = format!(
        "$p='{}'; for($i=0;$i -lt 90;$i++){{ if(-not (Test-Path -LiteralPath $p)){{ break }}; try{{ [IO.Directory]::Delete($p,$true); break }}catch{{ Start-Sleep -Seconds 1 }} }}",
        q
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    cmd.current_dir(std::env::temp_dir());
    hidden(&mut cmd);
    let _ = cmd.spawn();
}

fn schedule_self_delete() {
    if let Ok(exe) = env::current_exe() {
        let q = exe.display().to_string().replace('\'', "''");
        let script = format!(
            "$p='{}'; for($i=0;$i -lt 60;$i++){{ try{{ Remove-Item -LiteralPath $p -Force -ErrorAction Stop; break }}catch{{ Start-Sleep -Milliseconds 500 }} }}",
            q
        );
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
        cmd.current_dir(std::env::temp_dir());
        hidden(&mut cmd);
        let _ = cmd.spawn();
    }
}

fn browse_folder(en: bool) -> Option<PathBuf> {
    let desc = if en {
        "Choose the installation folder"
    } else {
        "选择安装位置"
    };
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
         $d.Description = {}; \
         $d.ShowNewFolderButton = $true; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::Out.Write($d.SelectedPath) }}",
        ps_quote(desc)
    );
    let out = run_powershell(&script).ok()?;
    if out.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(out.trim()))
    }
}

fn wait_for_program_unlock(path: &Path) {
    for _ in 0..150 {
        if !path.exists() {
            return;
        }
        match fs::OpenOptions::new().write(true).open(path) {
            Ok(file) => {
                drop(file);
                return;
            }
            Err(_) => thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}

fn desktop_shortcut_exists() -> bool {
    let script = "$p = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Folder Migration Assistant.lnk'; if (Test-Path -LiteralPath $p) { '1' } else { '0' }";
    run_powershell(script)
        .ok()
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

fn show_error_dialog(text: &str) {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.MessageBox]::Show({}, {}) | Out-Null",
        ps_quote(text),
        ps_quote("Folder Migration Assistant")
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-WindowStyle",
        "Hidden",
        "-Command",
        &script,
    ]);
    hidden(&mut cmd);
    let _ = cmd.status();
}

fn is_temp_path(path: &Path) -> bool {
    let Ok(temp) = env::temp_dir().canonicalize() else {
        return false;
    };
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    path.starts_with(temp)
}

fn run_silent_update(dir: &Path, en: bool) {
    let exe_path = dir.join("Folder Migration Assistant.exe");
    wait_for_program_unlock(&exe_path);
    let desktop = desktop_shortcut_exists();
    match do_install(dir, en, desktop, None) {
        Ok(()) => {
            let _ = Command::new(&exe_path).current_dir(dir).spawn();
            if env::current_exe().ok().map(|p| is_temp_path(&p)).unwrap_or(false) {
                schedule_self_delete();
            }
        }
        Err(err) => {
            let message = format!(
                "{}\n\n{}",
                msg(en, "自动更新失败。", "Automatic update failed."),
                err
            );
            let _ = fs::write(
                env::temp_dir().join("FolderMigrationAssistant-update-error.txt"),
                &message,
            );
            show_error_dialog(&message);
        }
    }
}

fn main() {
    // Explorer starts executables with their own folder as the working directory.
    // That would keep the installation folder locked even after its files are gone,
    // and child cleanup processes would inherit the same lock. Move to temp first.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let args: Vec<String> = env::args().collect();
    let mut uninstall = false;
    let mut silent_update = false;
    let mut update_dir: Option<PathBuf> = None;
    let mut from_temp: Option<PathBuf> = None;
    let mut lang_en: Option<bool> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--uninstall" => uninstall = true,
            "--silent-update" => silent_update = true,
            "--update-dir" => {
                if i + 1 < args.len() {
                    update_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 1;
                }
            }
            "--from-temp" => {
                if i + 1 < args.len() {
                    from_temp = Some(PathBuf::from(&args[i + 1]));
                    i += 1;
                }
            }
            "--lang" => {
                if i + 1 < args.len() {
                    lang_en = Some(args[i + 1].eq_ignore_ascii_case("en"));
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    // A user can double-click Uninstall.exe directly in the install folder;
    // treat the executable's own name as an uninstall request too.
    if !uninstall {
        if let Ok(cur) = env::current_exe() {
            if let Some(name) = cur.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case("Uninstall.exe")
                    || name.eq_ignore_ascii_case("FolderMigrationAssistant_uninstall.exe")
                    || name.eq_ignore_ascii_case("FolderMigrationAssistant_uninstall2.exe")
                {
                    uninstall = true;
                }
            }
        }
    }

    // Uninstall entry point: copy ourselves to a temp file, launch that copy,
    // and exit so the installation folder can be deleted completely.
    if uninstall && from_temp.is_none() {
        let cur = match env::current_exe() {
            Ok(p) => p,
            Err(_) => std::process::exit(1),
        };
        let install_dir = cur
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(default_install_dir);
        let en = lang_en.unwrap_or_else(|| {
            reg_query(APP_KEY, "InstallLanguage")
                .map(|v| v.eq_ignore_ascii_case("en"))
                .unwrap_or(false)
        });
        let temp_exe = env::temp_dir().join("FolderMigrationAssistant_uninstall.exe");
        let _ = fs::remove_file(&temp_exe);
        if fs::copy(&cur, &temp_exe).is_err() {
            let _ = fs::copy(&cur, env::temp_dir().join("FolderMigrationAssistant_uninstall2.exe"));
        }
        let temp_exe = if temp_exe.is_file() {
            temp_exe
        } else {
            env::temp_dir().join("FolderMigrationAssistant_uninstall2.exe")
        };
        let mut cmd = Command::new(&temp_exe);
        cmd.arg("--uninstall")
            .arg("--from-temp")
            .arg(&install_dir)
            .arg("--lang")
            .arg(if en { "en" } else { "zh" });
        let _ = cmd.spawn();
        return;
    }

    if silent_update {
        let dir = update_dir.unwrap_or_else(|| {
            env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(default_install_dir)
        });
        let en = lang_en.unwrap_or_else(|| {
            reg_query(APP_KEY, "InstallLanguage")
                .map(|v| v.eq_ignore_ascii_case("en"))
                .unwrap_or(false)
        });
        run_silent_update(&dir, en);
        return;
    }

    let ui = SetupWindow::new().expect("failed to create installer window");
    let default_dir = from_temp.clone().unwrap_or_else(default_install_dir);
    ui.set_install_path(default_dir.to_string_lossy().to_string().into());
    let initial_en = lang_en
        .or_else(|| {
            reg_query(APP_KEY, "InstallLanguage").map(|v| v.eq_ignore_ascii_case("en"))
        })
        .unwrap_or_else(system_prefers_english);
    ui.set_en(initial_en);
    if uninstall {
        ui.set_page(3);
    } else {
        ui.set_page(0);
    }

    {
        let weak = ui.as_weak();
        ui.on_set_language(move |en| {
            if let Some(ui) = weak.upgrade() {
                ui.set_en(en);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_toggle_desktop_shortcut(move || {
            if let Some(ui) = weak.upgrade() {
                let v = !ui.get_desktop_shortcut();
                ui.set_desktop_shortcut(v);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_browse(move || {
            let Some(ui) = weak.upgrade() else { return };
            let en = ui.get_en();
            if let Some(path) = browse_folder(en) {
                let text = normalize_path(&path.to_string_lossy());
                if !text.is_empty() {
                    ui.set_install_path(text.into());
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_install(move || {
            let Some(ui) = weak.upgrade() else { return };
            let en = ui.get_en();
            let raw = ui.get_install_path().to_string();
            let dir_text = normalize_path(&raw);
            if dir_text.is_empty() {
                ui.set_error_text(
                    msg(en, "请输入安装位置。", "Enter an installation folder.").into(),
                );
                return;
            }
            let dir = PathBuf::from(&dir_text);
            if dir.parent().is_none() || !dir.is_absolute() {
                ui.set_error_text(
                    msg(en, "安装位置必须是完整的绝对路径。", "The installation folder must be a full absolute path.").into(),
                );
                return;
            }
            let desktop = ui.get_desktop_shortcut();
            ui.set_error_text("".into());
            ui.set_progress(0.0);
            ui.set_status_text("".into());
            ui.set_page(1);
            let weak2 = weak.clone();
            thread::spawn(move || {
                let result = do_install(&dir, en, desktop, Some(&weak2));
                let path_text = dir.to_string_lossy().to_string();
                let weak_ui = weak2.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_ui.upgrade() {
                        match result {
                            Ok(()) => {
                                ui.set_install_path(path_text.into());
                                ui.set_installed_edition(
                                    msg(
                                        en,
                                        "已安装版本：中文版",
                                        "Installed edition: English (pure English interface)",
                                    )
                                    .into(),
                                );
                                ui.set_progress(1.0);
                                ui.set_page(2);
                            }
                            Err(err) => {
                                ui.set_error_text(err.into());
                                ui.set_status_text("".into());
                                ui.set_progress(0.0);
                                ui.set_page(0);
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_uninstall(move || {
            let Some(ui) = weak.upgrade() else { return };
            let en = ui.get_en();
            let raw = ui.get_install_path().to_string();
            let dir = PathBuf::from(normalize_path(&raw));
            ui.set_error_text("".into());
            ui.set_status_text("".into());
            ui.set_page(4);
            let weak2 = weak.clone();
            thread::spawn(move || {
                let result = do_uninstall(&dir, en, Some(&weak2));
                let weak_ui = weak2.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_ui.upgrade() {
                        match result {
                            Ok(()) => ui.set_page(5),
                            Err(err) => {
                                ui.set_error_text(err.into());
                                ui.set_page(3);
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_folder(move || {
            if let Some(ui) = weak.upgrade() {
                let dir = normalize_path(&ui.get_install_path());
                let _ = Command::new("explorer.exe").arg(dir).spawn();
            }
        });
    }
    {
        let weak = ui.as_weak();
        let from_temp_flag = from_temp.is_some();
        ui.on_finish(move || {
            if from_temp_flag {
                schedule_self_delete();
            }
            if let Some(ui) = weak.upgrade() {
                let _ = ui.hide();
            }
        });
    }

    let _ = ui.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_id_detection_matches_chinese_and_other_locales() {
        assert!(!lang_id_prefers_english(0x0804)); // zh-CN
        assert!(!lang_id_prefers_english(0x0404)); // zh-TW
        assert!(!lang_id_prefers_english(0x0c04)); // zh-HK
        assert!(lang_id_prefers_english(0x0409)); // en-US
        assert!(lang_id_prefers_english(0x0809)); // en-GB
        assert!(lang_id_prefers_english(0x0411)); // ja-JP
        assert!(lang_id_prefers_english(0x0407)); // de-DE
    }
}