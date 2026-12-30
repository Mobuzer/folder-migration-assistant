# Folder Migration Assistant v0.1.1 — 更新说明

发布时间：2026-12-30 · 适用：Windows 10 / 11 x64

本版为 v0.1.0 的补丁版本，为程序补上内置更新渠道。

## 本版内容

- **内置 GitHub 更新渠道**：主界面底栏新增当前版本号与「检查更新 / Check for Updates」按钮；更新渠道指向 `Mobuzer/folder-migration-assistant` 的 GitHub Releases（公开 API 不可用时自动回退到 Release 页面）。
- **检查与展示更新**：检查最新 Release、比较版本号；发现新版本时在弹窗内展示新版本号与更新说明，并提供「下载并安装 / Download and Install」。
- **安全下载与校验**：下载 `FolderMigrationAssistant-<版本>-Setup.exe` 到系统临时目录，使用 SHA-256 校验；优先使用 GitHub 资产摘要，没有摘要时读取并解析 `SHA256SUMS.txt`；校验失败不会启动安装包。
- **启动升级**：校验通过后启动下载的安装程序，并退出当前程序，由安装程序覆盖升级。
- **中英文同步**：中文版与纯英文版均包含更新检查界面与更新弹窗；版本号升至 `v0.1.1`，双语安装程序同步更新。

## 发布包说明

- `FolderMigrationAssistant-v0.1.1-Setup.exe`：双语安装程序，内嵌中文版与纯英文版程序。
- `FolderMigrationAssistant-v0.1.1-zh-portable.zip`：中文便携包，解压即用。
- `FolderMigrationAssistant-v0.1.1-en-portable.zip`：English 便携包，解压即用。
- `RELEASE_NOTES-v0.1.1.md`：本更新说明。
- `SHA256SUMS.txt`：发布包 SHA-256 校验和。

## 验证

- 主程序单元测试：37 项通过，0 失败，10 项真实系统测试默认忽略。
- 更新模块真实网络测试：`real_check_latest_returns_release` 与 `real_download_current_release_verifies_hash` 均通过，实际访问 GitHub 并下载、校验 `v0.1.0` 安装包。
- 本机 Windows 11：分别启动中文版与纯英文版 `v0.1.1`，确认底栏版本与「检查更新 / Check for Updates」显示正常；点击后实际访问 GitHub，当前 GitHub 最新版为 `v0.1.0`，程序正确弹出「已是最新版 v0.1.1 / You are already using the latest version v0.1.1」并展示更新渠道地址。

## 已知说明

- 更新检查与下载需要网络访问 GitHub；如果访问失败，界面会给出错误提示，不会继续安装。
- 当前程序内只提示「已是最新版」，因为 GitHub 上的最新 Release 仍为 `v0.1.0`；发布本版后即可用于后续版本升级。
- 安装程序未做商业代码签名，Windows SmartScreen 可能提示「未知发布者」；请以本页 Release 资产和 `SHA256SUMS.txt` 为准。
- 仅支持 Windows 10 / 11 x64；暂未提供 Linux / macOS 版本。