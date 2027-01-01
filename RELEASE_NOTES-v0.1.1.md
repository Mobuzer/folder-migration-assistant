# Folder Migration Assistant v0.1.1 — 更新说明

发布时间：2026-12-30 · 适用：Windows 10 / 11 x64

本版为 v0.1.0 的补丁版本，为程序补上内置更新渠道和全自动更新能力。

## 本版内容

- **内置 GitHub 更新渠道**：主界面底栏最右侧显示淡色、带下划线的当前版本号；点击版本号打开「检查更新 / Check for Updates」面板。更新渠道指向 `Mobuzer/folder-migration-assistant` 的 GitHub Releases（公开 API 不可用时自动回退到 Release 页面）。
- **自动检查与展示更新**：更新面板打开后自动检查最新 Release、比较版本号；发现新版本时显示当前版本、最新版本号与更新说明；已是最新版时显示当前版本和更新渠道地址。当 GitHub API 被限流或不可用时，会回退到 Release 页面并同时解析页面中的更新说明。
- **安全下载与校验**：点击「立即更新 / Update Now」后自动下载 `FolderMigrationAssistant-<版本>-Setup.exe` 到系统临时目录，使用 SHA-256 校验；优先使用 GitHub 资产摘要，没有摘要时读取并解析 `SHA256SUMS.txt`；校验失败不会启动安装包。
- **全自动静默更新**：校验通过后自动进入安装程序的静默更新模式：等待旧程序退出，替换程序文件，保留语言和桌面快捷方式状态，更新开始菜单快捷方式和卸载信息，随后自动重新启动新版本，无需手动操作安装向导。
- **中英文同步**：中文版与纯英文版均包含更新面板、自动更新流程和英文文案；版本号升至 `v0.1.1`，双语安装程序同步更新。
- **界面细节修正**：底栏两个按钮归为一组，当前版本号作为淡色下划线链接移到最右侧；底栏增加高度与上下内边距，按钮完全收进底栏内部，修复与上方背景框重叠的问题；顶部磁盘按钮高亮当前所在磁盘（点击磁盘或打开文件夹后保持选中），扫描磁盘改为工具栏内联状态，不再弹出整屏遮罩造成闪屏；批量迁移的「目标父文件夹」统一改为更易懂的「目标文件夹」。
- **单实例保护**：重复双击程序不会打开多个窗口，只会唤起并前置已有窗口。

## 发布包说明

- `FolderMigrationAssistant-v0.1.1-Setup.exe`：双语安装程序，内嵌中文版与纯英文版程序，支持正常安装和静默自动更新。
- `FolderMigrationAssistant-v0.1.1-zh-portable.zip`：中文便携包，解压即用。
- `FolderMigrationAssistant-v0.1.1-en-portable.zip`：English 便携包，解压即用。
- `RELEASE_NOTES-v0.1.1.md`：本更新说明。
- `SHA256SUMS.txt`：发布包 SHA-256 校验和。

## 验证

- 主程序单元测试：37 项通过，0 失败，10 项真实系统测试默认忽略。
- 更新模块真实网络测试：`real_check_latest_returns_release` 与 `real_download_current_release_verifies_hash` 均通过，实际访问 GitHub、确认更新说明非空，并下载、校验 `v0.1.0` 安装包；本机实测触发 API 限流时，Release 页面回退路径也能显示完整更新说明。
- 本机 Windows 11 界面验收：确认底栏版本号淡色下划线、点击后打开更新面板并自动检查，中英文版均无中文残留；在 GitHub 最新版仍为 `v0.1.0` 时正确显示「已是最新版 v0.1.1 / You are already using the latest version v0.1.1」。实测触发 GitHub API 限流时，Release 页面回退路径能显示完整更新说明。
- 静默自动更新模式实测：调用最终安装程序的 `--silent-update` 模式，在临时测试目录完成程序文件替换、语言/版本注册信息写入、快捷方式更新，并自动启动新版本；核对安装出的 exe 与英文版发布文件 SHA-256 完全一致。测试后已清理测试目录、注册表和快捷方式并恢复桌面快捷方式。
- 单实例实测：连续启动中文版两次、英文版两次，第二次启动均自动退出并把已有窗口带到前台，系统中始终只保留一个程序进程和一个窗口。
- **完整自动更新链路实测**：用临时构建的 `v0.1.0` 测试程序（不计入发布包）实际检查到 `v0.1.1`，点击「立即更新」后自动下载、校验、静默替换并重新启动为 `v0.1.1`，核对安装出的 exe 与中文版发布文件 SHA-256 完全一致，临时安装包与安装器也已自动清理；测试后已清理临时目录、注册表并恢复桌面快捷方式。

## 已知说明

- 更新检查与下载需要网络访问 GitHub；如果访问失败，更新面板会显示错误并允许重试，不会继续安装。
- 安装程序未做商业代码签名，Windows SmartScreen 可能提示「未知发布者」；请以本页 Release 资产和 `SHA256SUMS.txt` 为准。
- 仅支持 Windows 10 / 11 x64；暂未提供 Linux / macOS 版本。

---

# Folder Migration Assistant v0.1.1 — Release Notes (English)

Released: 2026-12-30 · Platform: Windows 10 / 11 x64

This is a patch release for v0.1.0 that adds the built-in update channel and fully automatic updates.

## What's New

- **Built-in GitHub update channel**: the footer shows the current version as a pale underlined link at the far right. Clicking it opens the Check for Updates panel. The channel points to GitHub Releases in `Mobuzer/folder-migration-assistant` (falls back to the Releases page if the public API is unavailable or rate-limited).
- **Automatic check and update details**: opening the panel checks the latest Release and compares versions. A newer version shows the current version, latest version, and release notes; if already current, the panel shows the current version and update channel address. When the GitHub API is rate-limited or unavailable, the Releases page fallback also parses the release notes.
- **Safe download and verification**: clicking "Update Now" downloads `FolderMigrationAssistant-<version>-Setup.exe` to the temporary directory and verifies SHA-256, preferring the GitHub asset digest or falling back to `SHA256SUMS.txt`. The installer is never launched if verification fails.
- **Fully automatic silent update**: after verification, the installer runs in silent update mode: waits for the old app to exit, replaces program files, keeps the selected language and desktop shortcut state, updates the Start Menu shortcut and uninstall registration, then restarts the new version automatically—no manual setup wizard steps.
- **Chinese and English editions**: both editions include the update panel, automatic updater, and English strings; version bumped to `v0.1.1`, with the bilingual installer rebuilt.
- **UI polish**: footer buttons are grouped together and the version link sits at the far right; the footer is taller with vertical padding so buttons no longer overlap the content frame above; the active drive button is highlighted (and stays highlighted after clicking a drive or opening a folder); drive scanning uses inline status without a full-screen overlay flash; batch-migration wording "目标父文件夹" was simplified to "目标文件夹" (Target folder) across UI, dialogs, and errors.
- **Single instance**: launching the app again does not open another window; it restores and focuses the existing window.

## Release Assets

- `FolderMigrationAssistant-v0.1.1-Setup.exe`: bilingual installer embedding both Chinese and pure English editions; supports normal install and silent automatic updates.
- `FolderMigrationAssistant-v0.1.1-zh-portable.zip`: Chinese portable package; extract and run.
- `FolderMigrationAssistant-v0.1.1-en-portable.zip`: English portable package; extract and run.
- `RELEASE_NOTES-v0.1.1.md`: these release notes (Chinese and English).
- `SHA256SUMS.txt`: SHA-256 checksums for release assets.

## Verification

- Unit tests: 37 passed, 0 failed, 10 real-system tests ignored by default.
- Real-network update tests: `real_check_latest_returns_release` and `real_download_current_release_verifies_hash` passed, contacting GitHub, confirming non-empty release notes, and downloading/verifying the `v0.1.0` installer; the Releases page fallback also displayed full release notes when the API was rate-limited.
- Windows 11 UI acceptance: checked the underlined footer version link, update panel and automatic check in both editions; the English edition contains no Chinese UI strings (Chinese folder names on disk remain unchanged); when the latest GitHub release was still `v0.1.0`, both editions correctly reported `v0.1.1` as current. The Releases page fallback displayed complete release notes during API rate limiting.
- Silent update test: the final installer's `--silent-update` mode replaced files in a temporary directory, wrote language/version registration, updated shortcuts, started the new version, and matched the English release executable's SHA-256. Test directories, registry entries, and shortcuts were cleaned up and the desktop shortcut restored.
- Single-instance test: launching the Chinese edition twice and the English edition twice showed that the second launch exits automatically and brings the existing window to the foreground, leaving one process and one window.
- **Full automatic update end-to-end**: a temporary `v0.1.0` test build detected `v0.1.1`, clicking Update Now downloaded, verified, silently replaced, and restarted as `v0.1.1`; the installed executable matched the Chinese release file's SHA-256. Temporary installer files were cleaned up and the desktop shortcut restored.
- Footer layout and disk highlight verified visually: buttons sit fully inside the footer with clear top/bottom spacing, and clicking C: highlights the C: drive button without a full-screen overlay flash.

## Notes

- Update checks and downloads require access to GitHub; on failure the panel shows an error and allows retrying without installing.
- The installer is not commercially code-signed; Windows SmartScreen may show "Unknown publisher". Rely on the Release assets and `SHA256SUMS.txt`.
- Windows 10 / 11 x64 only; Linux / macOS editions are not available yet.