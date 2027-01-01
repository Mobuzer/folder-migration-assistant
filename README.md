# Folder Migration Assistant（文件夹迁移助手）

**简体中文** | **English**

原生 **Rust + Slint** Windows 桌面程序：把文件夹安全迁移到新位置，自动识别并更新指向它的引用，支持预演、跨盘校验、失败恢复、批量迁移和撤销栈。

A native **Rust + Slint** Windows desktop app that safely moves folders to a new location, detects and updates references to them, and provides previews, cross-drive verification, rollback, batch migration, and an undo stack.

- 适用系统 / Platform：Windows 10 / 11 x64
- 界面语言 / UI languages：简体中文 / English（安装程序里选择，安装对应语言版本 · choose in the installer to install the matching edition）
- 发布下载 / Downloads：[GitHub Releases](https://github.com/Mobuzer/folder-migration-assistant/releases)

---

## 简体中文

### 主要功能

- **文件夹与磁盘**：左侧常用文件夹 / 磁盘扫描；当前磁盘按钮高亮提示；查看文件夹大小、文件数、占用程序、路径引用与关联软件；支持多磁盘和 U 盘热插拔刷新。
- **安全预演**：先列出原位置、新位置、将修改的引用和风险提示，确认后才移动文件。
- **占用与系统保护**：检测到程序占用时禁止迁移，不自动结束进程；Windows、Program Files、ProgramData、系统卷信息等关键目录和已安装软件目录禁止迁移。
- **迁移执行**：同盘移动；跨盘复制并逐字节校验；迁移前备份引用，修改失败自动回滚；日志与迁移报告可随时查看。迁移完成报告顶部以固定警示条明确提示：本工具只移动文件夹本身，不会自动修改计划任务、注册表、二进制配置、数据库或快捷方式中写死的旧路径，迁移后请打开相关软件确认路径。完成弹窗将日志与备份目录单独起行显示，并提供「复制日志路径」按钮一键复制到剪贴板；成功提示约 2 秒后自动收起，复制失败时显示具体原因（约 3 秒后收起，状态栏保留错误）。
- **路径引用更新**：支持快捷方式、可写的用户/系统环境变量、可写的注册表与文本配置文件（UTF-8 / UTF-16 LE / UTF-16 BE / GBK），以及 QQ `UserDataInfo.ini` 等已确认路径；无写权限、二进制或不确定的引用只提示、不自动改。
- **撤销与记录**：底部「撤销上次迁移」支持连续多步撤销；迁移记录可搜索、筛选、打开报告、修复旧引用、导出，查看数据目录路径与占用并一键打开数据目录；「从列表隐藏」只隐藏记录，「显示已隐藏」可展开查看灰色隐藏记录并单条「恢复显示」，「恢复已隐藏」可批量恢复，面板会提示已隐藏数量；「清理数据…」会永久删除全部日志、报告、备份、撤销记录、缓存与设置（弹窗明确提示不可恢复且不影响已迁移文件夹）；清理时只读文件会先解除只读再删除，被占用或无权限的文件会跳过并在结果中列出具体路径，其余内容继续清理；部分失败弹窗提供「打开数据目录」和「重试清理」按钮，关闭占用程序后可直接重试。
- **批量迁移**：批量勾选文件夹、统一预演与顺序执行，自动检查同名冲突、包含关系和目标盘剩余空间；批量完成可整批逆序撤销。
- **本机软件识别**：识别已安装软件和开始菜单快捷方式程序，展示关联关系；安装版软件目录只读展示、禁止迁移。
- **目标位置保护**：系统目录和已安装软件目录拦截，OneDrive 同步提示，目标盘剩余空间估算。
- **双语安装程序**：首次安装未保存过语言且未传入 `--lang` 时自动跟随 Windows 显示语言（中文系统默认中文，其他默认 English），也可在安装界面选择「中文 / English」，安装中文版或纯英文版并记录安装语言供卸载和静默更新沿用；程序运行中不提供实时切换语言菜单。按当前用户安装，创建桌面与开始菜单快捷方式并注册卸载信息，卸载后清理程序目录、快捷方式与注册表，保留 `%LOCALAPPDATA%\FolderMigrationAssistant` 中的迁移历史、日志、备份与设置；卸载页会显示该路径及手动清理说明。
- **纯英文界面**：English 版主界面、提示、错误信息、日志与扫描脚本均为英文；磁盘上的中文文件夹名保持原样。
- **单实例窗口**：重复双击程序不会打开多个窗口，只会把已有窗口恢复到前台。
- **纯手动更新渠道**：底栏最右侧的淡色下划线版本号可点击打开更新面板；程序启动时不会自动联网检查、没有后台定时轮询、没有遥测。只有手动点击版本号时才访问一次 GitHub Releases；发现新版本后点击「立即更新」自动下载、校验 SHA-256、静默安装并重新启动。

### 下载

在 [Releases](https://github.com/Mobuzer/folder-migration-assistant/releases) 下载 `v0.2.0`：

| 文件 | 说明 |
| --- | --- |
| `FolderMigrationAssistant-v0.2.0-Setup.exe` | 双语安装程序（推荐）：启动时选择中文或 English，自动安装对应版本 |
| `FolderMigrationAssistant-v0.2.0-zh-portable.zip` | 中文便携包，解压后直接运行 `Folder Migration Assistant.exe` |
| `FolderMigrationAssistant-v0.2.0-en-portable.zip` | 纯英文便携包，解压后直接运行 `Folder Migration Assistant.exe` |
| `RELEASE_NOTES-v0.2.0.md` | 中英文更新说明 |
| `SHA256SUMS.txt` | 发布包 SHA-256 校验和 |

安装程序未做商业代码签名，首次运行 Windows SmartScreen 可能提示「未知发布者」，选择「更多信息 → 仍要运行」即可。下载后可打开 PowerShell 运行下面的命令核对 SHA-256，与 Release 中的 `SHA256SUMS.txt` 对比：

```powershell
Get-FileHash .\FolderMigrationAssistant-v0.2.0-Setup.exe -Algorithm SHA256
```

### 使用提示

1. 运行安装程序，首次安装会自动跟随 Windows 显示语言（中文 / English），也可在右上角或安装语言卡片手动选择；安装后后续卸载与静默更新沿用已选语言。
2. 选择要迁移的文件夹，设置目标文件夹，点击预演，确认检查结果后执行迁移。
3. 迁移前请关闭正在使用该文件夹的程序；程序不会自动结束进程。
4. 迁移完成后，可在底部「迁移记录」查看日志与报告，或使用「撤销上次迁移」恢复。
5. 需要升级时点击底栏最右侧淡色下划线的版本号，打开更新面板；程序只会在这次手动点击后访问 GitHub Releases，发现新版本后点「立即更新」，程序会自动完成下载、校验、安装与重启。启动时不会自动检查，也没有后台轮询或遥测。

### 用户数据与清理

用户数据固定保存在 `%LOCALAPPDATA%\FolderMigrationAssistant`（即 `C:\Users\<用户名>\AppData\Local\FolderMigrationAssistant`），包含：

- `logs\`：每次迁移的日志、报告和引用备份（用于撤销与修复引用）
- `exports\`：手动导出的迁移记录 CSV
- `undo_stack.json`、`last_batch.json`、`last_receipt.json`：撤销栈和最近一次迁移凭据
- `window_size.txt`、`window_maximized.txt`、`last_target.txt`：窗口大小、最大化状态和上次目标路径
- `software_icons\`：本机软件识别用到的图标缓存

该目录**不随卸载删除**，以便保留撤销能力与迁移记录；体积不固定，随迁移历史、日志和引用备份数量增长，没有固定上限。软件内可在「迁移记录」面板查看当前路径与占用，点击「打开数据目录」直接打开，或点击「清理数据…」确认后清除全部数据（不可恢复，同时清除撤销记录，但不影响已迁移的文件夹；只读文件会先解除只读再删除，被占用或无权限的文件会跳过并列出路径，其余内容继续清理）；也可以关闭程序后手动删除整个 `%LOCALAPPDATA%\FolderMigrationAssistant` 文件夹。

### 构建

需要 Rust 工具链、MSVC 构建工具、Windows SDK（用于 `rc.exe` 嵌入图标）以及 Python 3（生成英文版）。

```powershell
# 中文版
cargo build --release --offline
# 产物：target/release/folder-migration-assistant.exe
# 复制为 dist/zh/Folder Migration Assistant.exe

# 英文版（生成临时源码并编译）
python scripts/localize.py
# 产物：dist/en/Folder Migration Assistant.exe

# 双语安装程序（内嵌上面两个 exe）
cargo build --release --offline --manifest-path installer/Cargo.toml
# 产物：installer/target/release/fma-installer.exe
# 复制为 dist/Folder Migration Assistant Setup.exe
```

### 许可

- 原创源码采用 **MIT** 许可，见 `LICENSE-MIT`。
- **二进制发行包**按 **GPL-3.0-only** 分发，见 `LICENSE`；本仓库公开的源码即对应源码获取来源。
- Slint 采用 GPL / 免版税 / 商业多许可；将来改为闭源分发或上架应用商店时需切换到 Slint 对应许可。

### 已知说明

- 仅支持 Windows 10 / 11 x64，暂未提供 Linux / macOS 版本。
- 安装程序未做商业代码签名。
- 部分引用（如计划任务、二进制配置、数据库、无写权限项）只提示、不自动修改；迁移完成报告会明确提醒，迁移后请打开相关软件确认路径。

---

## English

### Features

- **Folders and drives**: quick access to common folders and per-drive scanning; the active drive button stays highlighted; inspect folder size, file count, occupying processes, path references, and associated apps; supports multiple drives and USB hot-plug refresh.
- **Safe preview**: shows the original path, destination, references to update, and risk warnings before any file is moved.
- **In-use and system protection**: blocks migration when files are occupied by running programs and never terminates processes automatically; protects Windows, Program Files, ProgramData, System Volume Information, and installed app folders.
- **Migration engine**: same-drive moves; cross-drive copy with byte-by-byte verification; reference backups before changes and automatic rollback on failure; logs and migration reports are always available. The completion report explicitly notes that the tool only moves the folder itself and does not automatically update hardcoded old paths in scheduled tasks, the registry, binary configuration files, databases, or shortcuts; verify paths in related apps after migration.
- **Reference updates**: supports shortcuts, writable user/system environment variables, writable registry values, and text configuration files (UTF-8 / UTF-16 LE / UTF-16 BE / GBK), plus confirmed QQ `UserDataInfo.ini` paths; read-only, binary, or uncertain references are reported only and never changed automatically.
- **Undo and history**: the footer "Undo Last Migration" button supports multiple undo steps; migration history supports search, filtering, opening reports, repairing old references, exporting, viewing the data folder path and size, and opening the user data folder. "Hide from List" only hides records and the panel shows how many are hidden; "Restore Hidden" brings them back. "Clear Data…" permanently deletes all logs, reports, backups, undo records, cache, and settings (the confirmation dialog states this cannot be undone and does not affect already migrated folders).
- **Batch migration**: select multiple folders, preview together, and run in order; checks duplicate-name conflicts, nested selections, and destination free space; undo the whole batch in reverse order.
- **Installed software detection**: identifies installed programs and Start Menu shortcuts and shows their relationships; installed app folders are read-only and cannot be migrated.
- **Destination protection**: blocks system folders and installed app folders, warns about OneDrive sync, and estimates remaining destination space.
- **Bilingual installer**: choose 中文 / English at startup to install the Chinese or pure English edition; installs per-user, creates Desktop and Start Menu shortcuts, registers uninstall information, and removes program files/shortcuts/registry entries on uninstall while keeping migration history, logs, backups, and settings in `%LOCALAPPDATA%\FolderMigrationAssistant`; the uninstall page shows this path and how to remove it manually.
- **Pure English UI**: the English edition uses English for the main window, prompts, errors, logs, and scanning scripts; Chinese folder names on disk remain unchanged.
- **Single instance**: launching the app again does not open another window; it restores and focuses the existing window.
- **Manual-only updater**: the pale underlined version link at the far right of the footer opens the update panel. The app does not check for updates at startup, has no background polling, and has no telemetry. GitHub Releases is contacted only when you manually click the version link; when a new version is available, "Update Now" downloads, verifies SHA-256, installs silently, and restarts automatically.

### Download

Get `v0.2.0` from [Releases](https://github.com/Mobuzer/folder-migration-assistant/releases):

| File | Description |
| --- | --- |
| `FolderMigrationAssistant-v0.2.0-Setup.exe` | Bilingual installer (recommended): choose Chinese or English at startup and install the matching edition |
| `FolderMigrationAssistant-v0.2.0-zh-portable.zip` | Chinese portable package; extract and run `Folder Migration Assistant.exe` |
| `FolderMigrationAssistant-v0.2.0-en-portable.zip` | Pure English portable package; extract and run `Folder Migration Assistant.exe` |
| `RELEASE_NOTES-v0.2.0.md` | Bilingual release notes |
| `SHA256SUMS.txt` | SHA-256 checksums for release assets |

The installer is not commercially code-signed, so Windows SmartScreen may show "Unknown publisher" on first launch; choose "More info → Run anyway". After downloading, open PowerShell and run the command below, then compare the output with `SHA256SUMS.txt` in the Release:

```powershell
Get-FileHash .\FolderMigrationAssistant-v0.2.0-Setup.exe -Algorithm SHA256
```

### Usage

1. Run the installer and choose 中文 or English in the top-right switcher or the installation-language card.
2. Select the folder to migrate, choose the target folder, click Preview, confirm the checks, and start migration.
3. Close programs that are using the folder before migrating; the app never terminates processes automatically.
4. After migration, use "Migration History" in the footer to view logs and reports, or "Undo Last Migration" to restore.
5. To upgrade, click the pale underlined version number at the far right of the footer. GitHub Releases is contacted only after this manual click. When a new version is found, click "Update Now": the app downloads, verifies SHA-256, installs silently, and restarts automatically. There is no startup check, no background polling, and no telemetry.

### User Data & Cleanup

User data is stored in `%LOCALAPPDATA%\FolderMigrationAssistant` (i.e. `C:\Users\<username>\AppData\Local\FolderMigrationAssistant`) and contains:

- `logs\`: logs, reports, and reference backups for each migration (used for undo and reference repair)
- `exports\`: CSV migration history exports you created manually
- `undo_stack.json`, `last_batch.json`, `last_receipt.json`: undo stack and latest migration receipts
- `window_size.txt`, `window_maximized.txt`, `last_target.txt`: window size, maximized state, and last target path
- `software_icons\`: icon cache used by local software detection

This folder is **not removed by uninstalling**, so undo capability and migration history are preserved. Its size is not fixed and grows with migration history, logs, and reference backups. In the app, open the "Migration History" panel to view the current path and size, click "Open Data Folder" to open it directly, or click "Clear Data…" and confirm to delete all data (this cannot be undone and also removes undo records, but does not affect already migrated folders). You can also close the app and delete the entire `%LOCALAPPDATA%\FolderMigrationAssistant` folder manually.

### Build

Requires Rust, MSVC build tools, Windows SDK (for `rc.exe` icon embedding), and Python 3 (for the English edition).

```powershell
# Chinese edition
cargo build --release --offline
# Output: target/release/folder-migration-assistant.exe
# Copy to: dist/zh/Folder Migration Assistant.exe

# English edition (generates localized source and builds)
python scripts/localize.py
# Output: dist/en/Folder Migration Assistant.exe

# Bilingual installer (embeds both executables above)
cargo build --release --offline --manifest-path installer/Cargo.toml
# Output: installer/target/release/fma-installer.exe
# Copy to: dist/Folder Migration Assistant Setup.exe
```

### License

- Original source code is licensed under **MIT**; see `LICENSE-MIT`.
- **Binary release packages** are distributed under **GPL-3.0-only**; see `LICENSE`. The source code published in this repository is the corresponding source.
- Slint is available under GPL / royalty-free / commercial licenses; switch to the appropriate Slint license if the project becomes closed-source or is distributed through an app store.

### Notes

- Windows 10 / 11 x64 only; Linux / macOS editions are not available yet.
- The installer is not commercially code-signed.
- Some references (scheduled tasks, binary configuration, databases, read-only items) are reported only and not modified automatically; the migration completion report explicitly reminds you to verify paths in related apps after migration.