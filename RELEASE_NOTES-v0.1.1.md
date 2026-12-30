# Folder Migration Assistant v0.1.1 — 更新说明

发布时间：2026-12-30 · 适用：Windows 10 / 11 x64

本版为 v0.1.0 的补丁版本，为程序补上内置更新渠道和全自动更新能力。

## 本版内容

- **内置 GitHub 更新渠道**：主界面底栏在「迁移记录 / Migration History」旁边显示淡色、带下划线的当前版本号；点击版本号打开「检查更新 / Check for Updates」面板。更新渠道指向 `Mobuzer/folder-migration-assistant` 的 GitHub Releases（公开 API 不可用时自动回退到 Release 页面）。
- **自动检查与展示更新**：更新面板打开后自动检查最新 Release、比较版本号；发现新版本时显示当前版本、最新版本号与更新说明；已是最新版时显示当前版本和更新渠道地址。
- **安全下载与校验**：点击「立即更新 / Update Now」后自动下载 `FolderMigrationAssistant-<版本>-Setup.exe` 到系统临时目录，使用 SHA-256 校验；优先使用 GitHub 资产摘要，没有摘要时读取并解析 `SHA256SUMS.txt`；校验失败不会启动安装包。
- **全自动静默更新**：校验通过后自动进入安装程序的静默更新模式：等待旧程序退出，替换程序文件，保留语言和桌面快捷方式状态，更新开始菜单快捷方式和卸载信息，随后自动重新启动新版本，无需手动操作安装向导。
- **中英文同步**：中文版与纯英文版均包含更新面板、自动更新流程和英文文案；版本号升至 `v0.1.1`，双语安装程序同步更新。

## 发布包说明

- `FolderMigrationAssistant-v0.1.1-Setup.exe`：双语安装程序，内嵌中文版与纯英文版程序，支持正常安装和静默自动更新。
- `FolderMigrationAssistant-v0.1.1-zh-portable.zip`：中文便携包，解压即用。
- `FolderMigrationAssistant-v0.1.1-en-portable.zip`：English 便携包，解压即用。
- `RELEASE_NOTES-v0.1.1.md`：本更新说明。
- `SHA256SUMS.txt`：发布包 SHA-256 校验和。

## 验证

- 主程序单元测试：37 项通过，0 失败，10 项真实系统测试默认忽略。
- 更新模块真实网络测试：`real_check_latest_returns_release` 与 `real_download_current_release_verifies_hash` 均通过，实际访问 GitHub 并下载、校验 `v0.1.0` 安装包。
- 本机 Windows 11：分别启动中文版与纯英文版 `v0.1.1`，确认底栏淡色下划线版本号显示正常；点击后打开更新面板并实际访问 GitHub，当前 GitHub 最新版为 `v0.1.0`，程序正确显示「已是最新版 v0.1.1 / You are already using the latest version v0.1.1」。
- 静默自动更新模式实测：调用最终安装程序的 `--silent-update` 模式，在临时测试目录完成程序文件替换、语言/版本注册信息写入、快捷方式更新，并自动启动新版本；核对安装出的 exe 与英文版发布文件 SHA-256 完全一致。测试后已清理测试目录、注册表和快捷方式并恢复桌面快捷方式。

## 已知说明

- 更新检查与下载需要网络访问 GitHub；如果访问失败，更新面板会显示错误并允许重试，不会继续安装。
- 当前程序内只提示「已是最新版」，因为 GitHub 上的最新 Release 仍为 `v0.1.0`；发布本版后即可用于后续版本升级。
- 安装程序未做商业代码签名，Windows SmartScreen 可能提示「未知发布者」；请以本页 Release 资产和 `SHA256SUMS.txt` 为准。
- 仅支持 Windows 10 / 11 x64；暂未提供 Linux / macOS 版本。