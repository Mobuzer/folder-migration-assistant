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
- **迁移执行**：同盘移动；跨盘复制并逐字节校验；迁移前备份引用，修改失败自动回滚；日志与迁移报告可随时查看。
- **路径引用更新**：支持快捷方式、可写的用户/系统环境变量、可写的注册表与文本配置文件（UTF-8 / UTF-16 LE / UTF-16 BE / GBK），以及 QQ `UserDataInfo.ini` 等已确认路径；无写权限、二进制或不确定的引用只提示、不自动改。
- **撤销与记录**：底部「撤销上次迁移」支持连续多步撤销；迁移记录可搜索、筛选、打开报告或移除显示。
- **批量迁移**：批量勾选文件夹、统一预演与顺序执行，自动检查同名冲突、包含关系和目标盘剩余空间；批量完成可整批逆序撤销。
- **本机软件识别**：识别已安装软件和开始菜单快捷方式程序，展示关联关系；安装版软件目录只读展示、禁止迁移。
- **目标位置保护**：系统目录和已安装软件目录拦截，OneDrive 同步提示，目标盘剩余空间估算。
- **双语安装程序**：启动时可选「中文 / English」，安装中文版或纯英文版；按当前用户安装，创建桌面与开始菜单快捷方式并注册卸载信息，卸载后清理程序目录、快捷方式与注册表，保留用户迁移数据。
- **纯英文界面**：English 版主界面、提示、错误信息、日志与扫描脚本均为英文；磁盘上的中文文件夹名保持原样。
- **单实例窗口**：重复双击程序不会打开多个窗口，只会把已有窗口恢复到前台。
- **内置更新渠道**：底栏最右侧的淡色下划线版本号可点击打开更新面板；自动检查 GitHub Releases，发现新版本后点击「立即更新」自动下载、校验 SHA-256、静默安装并重新启动。

### 下载

在 [Releases](https://github.com/Mobuzer/folder-migration-assistant/releases) 下载 `v0.1.1`：

| 文件 | 说明 |
| --- | --- |
| `FolderMigrationAssistant-v0.1.1-Setup.exe` | 双语安装程序（推荐）：启动时选择中文或 English，自动安装对应版本 |
| `FolderMigrationAssistant-v0.1.1-zh-portable.zip` | 中文便携包，解压后直接运行 `Folder Migration Assistant.exe` |
| `FolderMigrationAssistant-v0.1.1-en-portable.zip` | 纯英文便携包，解压后直接运行 `Folder Migration Assistant.exe` |
| `RELEASE_NOTES-v0.1.1.md` | 中英文更新说明 |
| `SHA256SUMS.txt` | 发布包 SHA-256 校验和 |

安装程序未做商业代码签名，首次运行 Windows SmartScreen 可能提示「未知发布者」，选择「更多信息 → 仍要运行」即可；建议用 `SHA256SUMS.txt` 核对文件完整性。

### 使用提示

1. 运行安装程序，先在右上角或安装语言卡片选择「中文」或「English」。
2. 选择要迁移的文件夹，设置目标文件夹，点击预演，确认检查结果后执行迁移。
3. 迁移前请关闭正在使用该文件夹的程序；程序不会自动结束进程。
4. 迁移完成后，可在底部「迁移记录」查看日志与报告，或使用「撤销上次迁移」恢复。
5. 需要升级时点击底栏最右侧淡色下划线的版本号，打开更新面板；发现新版本后点「立即更新」，程序会自动完成下载、校验、安装与重启。更新检查与下载需要访问 GitHub。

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
- 部分引用（如计划任务、二进制配置、数据库、无写权限项）只提示、不自动修改；迁移完成后仍建议打开相关软件确认路径。

---

## English

### Features

- **Folders and drives**: quick access to common folders and per-drive scanning; the active drive button stays highlighted; inspect folder size, file count, occupying processes, path references, and associated apps; supports multiple drives and USB hot-plug refresh.
- **Safe preview**: shows the original path, destination, references to update, and risk warnings before any file is moved.
- **In-use and system protection**: blocks migration when files are occupied by running programs and never terminates processes automatically; protects Windows, Program Files, ProgramData, System Volume Information, and installed app folders.
- **Migration engine**: same-drive moves; cross-drive copy with byte-by-byte verification; reference backups before changes and automatic rollback on failure; logs and migration reports are always available.
- **Reference updates**: supports shortcuts, writable user/system environment variables, writable registry values, and text configuration files (UTF-8 / UTF-16 LE / UTF-16 BE / GBK), plus confirmed QQ `UserDataInfo.ini` paths; read-only, binary, or uncertain references are reported only and never changed automatically.
- **Undo and history**: the footer "Undo Last Migration" button supports multiple undo steps; migration history supports search, filtering, opening reports, and hiding entries.
- **Batch migration**: select multiple folders, preview together, and run in order; checks duplicate-name conflicts, nested selections, and destination free space; undo the whole batch in reverse order.
- **Installed software detection**: identifies installed programs and Start Menu shortcuts and shows their relationships; installed app folders are read-only and cannot be migrated.
- **Destination protection**: blocks system folders and installed app folders, warns about OneDrive sync, and estimates remaining destination space.
- **Bilingual installer**: choose 中文 / English at startup to install the Chinese or pure English edition; installs per-user, creates Desktop and Start Menu shortcuts, registers uninstall information, and removes program files/shortcuts/registry entries on uninstall while keeping user migration data.
- **Pure English UI**: the English edition uses English for the main window, prompts, errors, logs, and scanning scripts; Chinese folder names on disk remain unchanged.
- **Single instance**: launching the app again does not open another window; it restores and focuses the existing window.
- **Built-in updater**: the pale underlined version link at the far right of the footer opens the update panel; it checks GitHub Releases and, when a new version is available, "Update Now" downloads, verifies SHA-256, installs silently, and restarts automatically.

### Download

Get `v0.1.1` from [Releases](https://github.com/Mobuzer/folder-migration-assistant/releases):

| File | Description |
| --- | --- |
| `FolderMigrationAssistant-v0.1.1-Setup.exe` | Bilingual installer (recommended): choose Chinese or English at startup and install the matching edition |
| `FolderMigrationAssistant-v0.1.1-zh-portable.zip` | Chinese portable package; extract and run `Folder Migration Assistant.exe` |
| `FolderMigrationAssistant-v0.1.1-en-portable.zip` | Pure English portable package; extract and run `Folder Migration Assistant.exe` |
| `RELEASE_NOTES-v0.1.1.md` | Bilingual release notes |
| `SHA256SUMS.txt` | SHA-256 checksums for release assets |

The installer is not commercially code-signed, so Windows SmartScreen may show "Unknown publisher" on first launch; choose "More info → Run anyway". Verify file integrity with `SHA256SUMS.txt`.

### Usage

1. Run the installer and choose 中文 or English in the top-right switcher or the installation-language card.
2. Select the folder to migrate, choose the target folder, click Preview, confirm the checks, and start migration.
3. Close programs that are using the folder before migrating; the app never terminates processes automatically.
4. After migration, use "Migration History" in the footer to view logs and reports, or "Undo Last Migration" to restore.
5. To upgrade, click the pale underlined version number at the far right of the footer. When a new version is found, click "Update Now": the app downloads, verifies SHA-256, installs silently, and restarts automatically. Update checks and downloads require access to GitHub.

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
- Some references (scheduled tasks, binary configuration, databases, read-only items) are reported only and not modified automatically; verify paths in related apps after migration.