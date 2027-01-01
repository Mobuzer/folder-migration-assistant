# Folder Migration Assistant v0.2.0 — 更新说明

发布时间：2027-01-01 · 适用：Windows 10 / 11 x64

本版在 v0.1.1 基础上补齐迁移结果提示、用户数据透明度与发布校验引导。

## 本版内容

- **迁移完成报告增加引用提示**：单次迁移、批量迁移及部分完成的弹窗报告中新增固定警示条（不随报告滚动消失），日志中同样记录：本工具只移动文件夹本身，不会自动修改计划任务、注册表、二进制配置、数据库或快捷方式中写死的旧路径；迁移完成后请打开相关软件确认路径，必要时手动更新引用。完成弹窗将日志与备份目录单独起行显示并加宽弹窗，同时新增「复制日志路径 / Copy Log Path」按钮，一键把完整路径写入剪贴板并显示成功反馈；成功提示约 2 秒后自动收起，失败时显示具体原因（约 3 秒后收起，状态栏保留错误）。
- **用户数据更透明**：README 新增「用户数据与清理」说明，列明数据固定保存在 `%LOCALAPPDATA%\FolderMigrationAssistant`，包含迁移日志/报告/引用备份、导出记录、撤销栈、窗口状态、上次目标路径和软件图标缓存；体积随历史记录增长，没有固定上限，卸载不会删除。
- **打开数据目录与清理**：迁移记录面板新增「打开数据目录 / Open Data Folder」按钮，并显示当前数据目录路径与占用体积；「从列表隐藏 / Hide from List」只隐藏记录、不删数据，面板显示已隐藏数量，提供「显示已隐藏 / Show Hidden」展开灰色隐藏记录并单条「恢复显示 / Restore」，也保留「恢复已隐藏 / Restore Hidden」批量恢复；「清理数据… / Clear Data…」会先弹窗确认，再永久删除数据目录中的全部日志、报告、导出记录、引用备份、撤销记录、软件图标缓存和界面设置，并提示撤销记录会一并删除、已迁移文件夹本身不受影响。清理遇只读文件会先解除只读属性再删除；个别文件被占用或无权限时跳过并在结果中列出具体路径，其余数据继续清理；部分清理失败弹窗新增「打开数据目录 / Open Data Folder」与「重试清理 / Retry Clear」按钮，可在解除占用后直接重试。
- **安装器首次运行自动跟随系统语言**：安装界面在未传入 `--lang` 且没有已保存安装语言时，读取 Windows 显示语言自动选择中文或 English（所有中文变体默认中文，其余默认 English），用户仍可手动切换；程序内不增加实时切换语言菜单。
- **全新应用图标**：采用新版黑白线稿文件夹迁移图标（9 档多尺寸 ICO 与 256×256 PNG），程序窗口、嵌入 exe 图标、安装程序及桌面/开始菜单快捷方式统一更新。
- **卸载页补充残留数据提示**：卸载确认页与卸载完成页显示 `%LOCALAPPDATA%\FolderMigrationAssistant` 路径，并提示如需彻底清除请手动删除该文件夹。
- **纯手动更新说明**：明确程序不会在启动时自动联网检查、没有后台定时轮询、没有遥测；只有用户手动点击底栏版本号时才访问一次 GitHub Releases，发现新版本后由用户点击「立即更新」才下载、校验 SHA-256、静默安装并重启。
- **下载校验引导**：README 与 Release 说明提供可直接复制的 PowerShell 校验命令，并说明安装程序未做代码签名、SmartScreen 提示属于正常现象。
- **延续 v0.1.1 的改进**：单实例窗口（重复双击只唤起已有窗口）、底栏排版修复、磁盘高亮、扫描不闪屏、中英文双语界面与双语安装程序。

## 发布包说明

- `FolderMigrationAssistant-v0.2.0-Setup.exe`：双语安装程序，内嵌中文版与纯英文版程序。
- `FolderMigrationAssistant-v0.2.0-zh-portable.zip`：中文便携包，解压即用。
- `FolderMigrationAssistant-v0.2.0-en-portable.zip`：English 便携包，解压即用。
- `RELEASE_NOTES-v0.2.0.md`：本更新说明（中英文）。
- `SHA256SUMS.txt`：发布包 SHA-256 校验和。

## 下载后校验（PowerShell）

安装程序未做商业代码签名，首次运行 Windows SmartScreen 可能提示「未知发布者」，选择「更多信息 → 仍要运行」即可。下载后可打开 PowerShell 运行：

```powershell
Get-FileHash .\FolderMigrationAssistant-v0.2.0-Setup.exe -Algorithm SHA256
```

将输出与 `SHA256SUMS.txt` 中对应文件名后的 SHA-256 值对比，一致即可放心运行。

## 验证

- 单元测试：41 项通过，0 失败，10 项真实系统测试默认忽略；安装器语言检测 1 项通过；英文版 localize 720 处替换、0 条未翻译。
- 真机验收（Windows 11 主桌面，验收前备份、验收后按 SHA-256 完整恢复真实用户数据）：迁移记录「显示已隐藏」展开灰色隐藏记录与「已隐藏」标签，单条「恢复显示」后隐藏计数归零且记录恢复正常样式；真实小文件夹迁移的完成弹窗日志目录单独起行、完整路径单行显示，点击「复制日志路径」后剪贴板内容与路径完全一致并提示已复制；在数据目录放置只读文件和被占用文件后执行「清理数据…」，只读文件被正常删除，被占用文件及其系统错误被列出，其余内容继续清理并显示部分失败报告。另通过单元测试覆盖读取只读文件清理与继续清理行为。
- 迁移完成弹窗的引用提示已改为顶部固定警示条并覆盖单次、批量及部分完成路径（编译与测试通过）。
- 安装程序卸载确认页与完成页已实测：显示残留数据路径和手动清理提示。
- 本轮补充真机验收：删除本机旧快捷方式后，在无 `InstallLanguage`、无旧安装目录的干净状态下运行新版 `Folder Migration Assistant Setup.exe`，首次启动安装界面自动选中中文且完成页显示「已安装版本：中文版」，安装 `0.2.0` 到 `%LOCALAPPDATA%\Programs\Folder Migration Assistant`，桌面与开始菜单快捷方式、卸载注册表项和 `InstallLanguage=zh` 均正确；部分清理失败弹窗实测显示「打开数据目录」「重试清理」，解除文件占用后点「重试清理」成功清理全部数据；复制日志路径成功反馈约 2 秒自动收起（状态栏保留提示），临时迁移验证后已撤销并完整还原真实用户数据。

## 已知说明

- 更新检查与下载需要网络访问 GitHub；启动时不会自动访问，只有手动点击版本号才会检查。
- 部分引用（计划任务、二进制配置、数据库、无写权限项）只提示、不自动修改；迁移完成报告会明确提醒，迁移后请打开相关软件确认路径。
- 仅支持 Windows 10 / 11 x64；暂未提供 Linux / macOS 版本。

---

# Folder Migration Assistant v0.2.0 — Release Notes (English)

Released: 2027-01-01 · Platform: Windows 10 / 11 x64

This release builds on v0.1.1 with clearer migration result notices, user data transparency, and download verification guidance.

## What's New

- **Reference notice in completion reports**: single, batch, and partially completed migration dialogs and logs now explicitly state that the tool only moves the folder itself and does NOT automatically update hardcoded old paths in scheduled tasks, the registry, binary configuration files, databases, or shortcuts; open the related apps after migration to verify paths and update references manually if needed. The completion dialog now shows the logs and backups folder on its own line in a wider dialog, and adds a "Copy Log Path" button that copies the full path to the clipboard with confirmation feedback.
- **Transparent user data**: README adds a "User Data & Cleanup" section documenting that data is stored in `%LOCALAPPDATA%\FolderMigrationAssistant`, including migration logs/reports/reference backups, exports, undo stack, window state, last target path, and software icon cache. Size grows with history and has no fixed limit; uninstalling keeps the folder.
- **Open Data Folder and cleanup**: the Migration History panel now includes an "Open Data Folder" button plus the current data folder path and size. "Hide from List" only hides records without deleting data, shows the hidden count, and provides "Show Hidden" to reveal greyed-out hidden records with a per-record "Restore" button; "Restore Hidden" remains available for restoring all. "Clear Data…" opens a confirmation dialog and then permanently deletes all logs, reports, exports, reference backups, undo records, software icon cache, and UI settings in the data folder, warning that undo records are removed while already migrated folders are unaffected. Read-only files are made writable and deleted; files locked by other processes or lacking permission are skipped and listed with their paths while the rest of the data is still cleared.
- **Installer follows the system language on first run**: when `--lang` is not supplied and no installed language is saved yet, the installer reads the Windows display language to preset Chinese or English (all Chinese variants default to Chinese, others to English) while still allowing manual switching; no in-app live language switch menu is added.
- **New application icon**: adopts a refreshed black-and-white line-art folder migration icon (9-size multi-frame ICO and 256×256 PNG), applied consistently to the app window, embedded executable icon, installer, and desktop/Start Menu shortcuts.
- **Uninstall page data note**: both the uninstall confirmation and completion pages show `%LOCALAPPDATA%\FolderMigrationAssistant` and explain that the folder must be deleted manually for a complete cleanup.
- **Manual-only update clarification**: the app does not check for updates at startup, has no background polling, and has no telemetry. GitHub Releases is contacted only once when the user manually clicks the footer version link; a new version is downloaded, SHA-256 verified, silently installed, and restarted only after the user clicks "Update Now".
- **Download verification guidance**: README and Release notes include a copy-ready PowerShell hash command and explain that the installer is not code-signed and SmartScreen warnings are expected.
- **Carried over from v0.1.1**: single-instance window (double-clicking again focuses the existing window), footer layout fix, active-drive highlight, inline disk scan without flash, bilingual UI, and bilingual installer.

## Release Assets

- `FolderMigrationAssistant-v0.2.0-Setup.exe`: bilingual installer embedding both Chinese and pure English editions.
- `FolderMigrationAssistant-v0.2.0-zh-portable.zip`: Chinese portable package; extract and run.
- `FolderMigrationAssistant-v0.2.0-en-portable.zip`: English portable package; extract and run.
- `RELEASE_NOTES-v0.2.0.md`: these release notes (Chinese and English).
- `SHA256SUMS.txt`: SHA-256 checksums for release assets.

## Verify After Download (PowerShell)

The installer is not commercially code-signed; Windows SmartScreen may show "Unknown publisher" on first launch. Choose "More info → Run anyway". After downloading, open PowerShell and run:

```powershell
Get-FileHash .\FolderMigrationAssistant-v0.2.0-Setup.exe -Algorithm SHA256
```

Compare the output with the SHA-256 listed next to the matching file name in `SHA256SUMS.txt`; if they match, the file is intact.

## Verification

- Unit tests: 41 passed, 0 failed, 10 real-system tests ignored by default; installer language detection: 1 passed; English localization: 720 replacements, 0 untranslated strings.
- Real-machine verification on Windows 11 (real user data backed up beforehand and restored byte-for-byte using SHA-256 afterwards): "Show Hidden" revealed a greyed hidden record with a "Hidden" tag, and per-record "Restore" returned it to the normal list with the hidden count cleared. A real small-folder migration showed the logs folder on its own line in the completion dialog with the full path fitting on one line; clicking "Copy Log Path" put the exact path on the clipboard with confirmation feedback. With a read-only file and a locked file placed in the data folder, "Clear Data…" deleted the read-only file, listed the locked file with its system error, and continued clearing the rest with a partial-failure report. Unit tests also cover clearing read-only files and continuing past blocked entries.
- Migration completion dialog now shows the reference notice as a fixed banner at the top for single, batch, and partial-completion paths (build and tests passed).
- Installer uninstall confirmation and completion pages verified: they display the retained data path and manual cleanup instructions.

## Notes

- Update checks and downloads require access to GitHub; the app never checks at startup and only checks when the version link is clicked manually.
- Some references (scheduled tasks, binary configuration, databases, read-only items) are reported only and not modified automatically; the completion report explicitly reminds you to verify paths in related apps after migration.
- Windows 10 / 11 x64 only; Linux / macOS editions are not available yet.
