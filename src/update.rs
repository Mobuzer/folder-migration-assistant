use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::Value;

use crate::util::{encode_ps_script, path_to_string};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Built-in update channel: public GitHub repository of this program.
pub const UPDATE_REPO: &str = "Mobuzer/folder-migration-assistant";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The English build rewrites this marker through locales/en.map.
pub const APP_LOCALE_MARKER: &str = "fma-locale-zh";

#[derive(Clone, Debug, Default)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateInfo {
    pub tag: String,
    pub body: String,
    pub html_url: String,
    pub assets: Vec<UpdateAsset>,
}

#[derive(Deserialize)]
struct RawUpdate {
    #[serde(default)]
    tag: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Value,
}

fn run_powershell(script: &str) -> Result<String, String> {
    let script_path = encode_ps_script(script);
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&script_path);
    let output = output.map_err(|e| format!("启动 PowerShell 失败: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() || stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !stderr.is_empty() {
            return Err(stderr);
        }
        if !stdout.is_empty() {
            return Err(stdout);
        }
        return Err("PowerShell 没有返回结果".to_string());
    }
    Ok(stdout)
}

fn release_check_script() -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$repo = '{}'
$headers = @{{ 'User-Agent' = 'FolderMigrationAssistant'; 'Accept' = 'application/vnd.github+json' }}
$out = $null
try {{
    $r = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers $headers
    $assets = New-Object System.Collections.ArrayList
    foreach ($a in $r.assets) {{
        $digest = [string]$a.digest
        [void]$assets.Add([ordered]@{{ name = [string]$a.name; url = [string]$a.browser_download_url; size = [int64]$a.size; sha256 = $digest }})
    }}
    $out = [ordered]@{{ tag = [string]$r.tag_name; name = [string]$r.name; body = [string]$r.body; html_url = [string]$r.html_url; assets = @($assets) }}
}} catch {{
    $page = Invoke-WebRequest -Uri "https://github.com/$repo/releases/latest" -MaximumRedirection 5 -UseBasicParsing
    $final = [string]$page.BaseResponse.ResponseUri.AbsoluteUri
    $tag = ''
    if ($final -match '/tag/(v[0-9][^/?#]*)') {{ $tag = $Matches[1] }} else {{ throw 'cannot resolve latest release tag' }}
    $html = $page.Content
    if ($html -is [byte[]]) {{ $html = [System.Text.Encoding]::UTF8.GetString($html) }}
    $body = ''
    $mb = [regex]::Match($html, '(?s)<div[^>]*class="[^"]*markdown-body[^"]*"[^>]*>(.*?)</div>')
    if ($mb.Success) {{
        $b = $mb.Groups[1].Value
        $b = [regex]::Replace($b, '(?i)<br\s*/?>', "`n")
        $b = [regex]::Replace($b, '(?i)</(p|h[1-6]|li|ul|ol|pre|blockquote)>', "`n")
        $b = [regex]::Replace($b, '(?i)<li[^>]*>', '- ')
        $b = [regex]::Replace($b, '<[^>]+>', '')
        $b = [System.Net.WebUtility]::HtmlDecode($b)
        $b = $b.Replace("`r`n", "`n")
        $b = [regex]::Replace($b, "\n{{3,}}", "`n`n").Trim()
        $body = $b
    }}
    $assets = New-Object System.Collections.ArrayList
    $asset_html = (Invoke-WebRequest -Uri "https://github.com/$repo/releases/expanded_assets/$tag" -UseBasicParsing).Content
    if ($asset_html -is [byte[]]) {{ $asset_html = [System.Text.Encoding]::UTF8.GetString($asset_html) }}
    foreach ($m in [regex]::Matches($asset_html, 'href="([^"]*/releases/download/[^"]+)"')) {{
        $href = $m.Groups[1].Value.Replace('&amp;', '&')
        if ($href.StartsWith('/')) {{ $href = 'https://github.com' + $href }}
        $name = $href.Substring($href.LastIndexOf('/') + 1)
        [void]$assets.Add([ordered]@{{ name = [System.Uri]::UnescapeDataString($name); url = $href; size = 0; sha256 = '' }})
    }}
    $out = [ordered]@{{ tag = $tag; name = $tag; body = $body; html_url = "https://github.com/$repo/releases/tag/$tag"; assets = @($assets) }}
}}
$out | ConvertTo-Json -Depth 6
"#,
        UPDATE_REPO.replace('\'', "''")
    )
}

pub fn check_latest() -> Result<UpdateInfo, String> {
    let script = release_check_script();
    let text = run_powershell(&script)?;
    let start = text
        .find('{')
        .ok_or_else(|| "更新检查脚本没有返回 JSON".to_string())?;
    let end = text.rfind('}').unwrap_or(text.len().saturating_sub(1));
    let json = &text[start..=end.min(text.len().saturating_sub(1))];
    let raw: RawUpdate =
        serde_json::from_str(json).map_err(|e| format!("解析更新信息失败: {}", e))?;
    let mut assets = Vec::new();
    match raw.assets {
        Value::Array(arr) => {
            for item in arr {
                let asset: UpdateAsset = serde_json::from_value(item)
                    .map_err(|e| format!("解析更新信息失败: {}", e))?;
                assets.push(normalize_asset(asset));
            }
        }
        Value::Object(_) => {
            let asset: UpdateAsset = serde_json::from_value(raw.assets)
                .map_err(|e| format!("解析更新信息失败: {}", e))?;
            assets.push(normalize_asset(asset));
        }
        _ => {}
    }
    Ok(UpdateInfo {
        tag: raw.tag.trim().to_string(),
        body: raw.body.trim().to_string(),
        html_url: raw.html_url.trim().to_string(),
        assets,
    })
}

fn normalize_asset(mut a: UpdateAsset) -> UpdateAsset {
    a.name = a.name.trim().to_string();
    a.url = a.url.trim().to_string();
    a.sha256 = a.sha256.trim().trim_start_matches("sha256:").to_lowercase();
    a
}

impl<'de> Deserialize<'de> for UpdateAsset {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Helper {
            #[serde(default)]
            name: String,
            #[serde(default)]
            url: String,
            #[serde(default)]
            sha256: String,
        }
        let h = Helper::deserialize(deserializer)?;
        Ok(UpdateAsset {
            name: h.name,
            url: h.url,
            sha256: h.sha256,
        })
    }
}

fn version_parts(s: &str) -> Vec<u64> {
    let t = s.trim().trim_start_matches(['v', 'V']);
    let core = t.split(['-', '+', ' ']).next().unwrap_or(t);
    core.split('.')
        .map(|p| p.trim().parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let a = version_parts(latest);
    let b = version_parts(current);
    if a.is_empty() || a.iter().all(|x| *x == 0) {
        return false;
    }
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

pub fn setup_asset(info: &UpdateInfo) -> Option<&UpdateAsset> {
    let expected = format!("FolderMigrationAssistant-{}-Setup.exe", info.tag);
    info.assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&expected))
        .or_else(|| {
            info.assets
                .iter()
                .find(|a| a.name.to_lowercase().ends_with("-setup.exe") && !a.url.is_empty())
        })
}

fn quote_ps(s: &str) -> String {
    s.replace('\'', "''")
}

fn fetch_text_script(url: &str) -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$headers = @{{ 'User-Agent' = 'FolderMigrationAssistant' }}
$r = Invoke-WebRequest -Uri '{}' -Headers $headers -UseBasicParsing
$c = $r.Content
if ($c -is [byte[]]) {{ $c = [System.Text.Encoding]::UTF8.GetString($c) }}
$c
"#,
        quote_ps(url)
    )
}

fn fetch_sha256sums(tag: &str) -> Result<String, String> {
    let url = format!(
        "https://github.com/{}/releases/download/{}/SHA256SUMS.txt",
        UPDATE_REPO, tag
    );
    run_powershell(&fetch_text_script(&url))
}

fn digest_from_sums(sums: &str, file_name: &str) -> Option<String> {
    for line in sums.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim().to_lowercase();
        let name = parts.collect::<Vec<_>>().join(" ");
        let name = name.trim_start_matches('*').trim();
        if name.eq_ignore_ascii_case(file_name) && hash.len() == 64 {
            return Some(hash);
        }
    }
    None
}

fn download_script(url: &str, out_path: &str) -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$headers = @{{ 'User-Agent' = 'FolderMigrationAssistant' }}
$out = '{}'
if (Test-Path -LiteralPath $out) {{ Remove-Item -LiteralPath $out -Force }}
Invoke-WebRequest -Uri '{}' -Headers $headers -OutFile $out -UseBasicParsing
$sha = [System.Security.Cryptography.SHA256]::Create()
$fs = [System.IO.File]::OpenRead($out)
try {{ $hash = [BitConverter]::ToString($sha.ComputeHash($fs)).Replace('-', '').ToLower() }} finally {{ $fs.Close(); $sha.Dispose() }}
$hash
"#,
        quote_ps(out_path),
        quote_ps(url)
    )
}

/// Download the latest installer to temp and verify SHA-256. Does not launch it.
pub fn download_update(info: &UpdateInfo) -> Result<PathBuf, String> {
    let asset = setup_asset(info)
        .ok_or_else(|| "最新版本信息中没有安装程序资产".to_string())?;
    if asset.url.is_empty() {
        return Err("安装程序下载地址为空".to_string());
    }
    let mut expected = asset.sha256.clone();
    if expected.len() != 64 {
        let sums = fetch_sha256sums(&info.tag)?;
        expected = digest_from_sums(&sums, &asset.name)
            .ok_or_else(|| "无法获取安装程序的 SHA-256 校验值".to_string())?;
    }
    if expected.len() != 64 {
        return Err("无法获取安装程序的 SHA-256 校验值".to_string());
    }
    let file_name = format!("FolderMigrationAssistant-{}-Setup.exe", info.tag);
    let out_path = std::env::temp_dir().join(file_name);
    let script = download_script(&asset.url, &path_to_string(&out_path));
    let actual = run_powershell(&script)?.trim().to_lowercase();
    if actual != expected {
        let _ = fs::remove_file(&out_path);
        return Err("安装程序校验失败：SHA-256 不匹配".to_string());
    }
    if !out_path.is_file() {
        return Err("下载完成但没有找到安装程序文件".to_string());
    }
    Ok(out_path)
}

pub fn launch_installer(path: &Path, install_dir: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("下载的安装程序不存在".to_string());
    }
    let lang = if APP_LOCALE_MARKER == "fma-locale-en" {
        "en"
    } else {
        "zh"
    };
    Command::new(path)
        .arg("--silent-update")
        .arg("--update-dir")
        .arg(install_dir)
        .arg("--lang")
        .arg(lang)
        .current_dir(std::env::temp_dir())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("启动安装程序失败: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare_handles_v_prefix_and_components() {
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.1.1"));
        assert!(!is_newer("bogus", "0.1.0"));
    }

    #[test]
    fn selects_setup_asset() {
        let info = UpdateInfo {
            tag: "v0.1.1".into(),
            assets: vec![
                UpdateAsset {
                    name: "FolderMigrationAssistant-v0.1.1-zh-portable.zip".into(),
                    url: "u1".into(),
                    sha256: String::new(),
                },
                UpdateAsset {
                    name: "FolderMigrationAssistant-v0.1.1-Setup.exe".into(),
                    url: "u2".into(),
                    sha256: "ABC".into(),
                },
            ],
            ..Default::default()
        };
        let a = setup_asset(&info).unwrap();
        assert_eq!(a.url, "u2");
    }

    #[test]
    fn parses_sha256sums_line() {
        let sums = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  FolderMigrationAssistant-v0.1.1-Setup.exe\n";
        assert_eq!(
            digest_from_sums(sums, "FolderMigrationAssistant-v0.1.1-Setup.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    #[ignore]
    fn real_check_latest_returns_release() {
        let info = check_latest().expect("check latest");
        assert!(info.tag.starts_with('v'));
        assert!(setup_asset(&info).is_some());
        assert!(!info.body.trim().is_empty(), "release notes should be present");
    }

    #[test]
    #[ignore]
    fn real_download_current_release_verifies_hash() {
        let tag = std::env::var("FMA_TEST_RELEASE_TAG").unwrap_or_else(|_| "v0.1.0".to_string());
        let info = UpdateInfo {
            tag: tag.clone(),
            body: String::new(),
            html_url: String::new(),
            assets: vec![UpdateAsset {
                name: format!("FolderMigrationAssistant-{}-Setup.exe", tag),
                url: format!(
                    "https://github.com/{}/releases/download/{}/FolderMigrationAssistant-{}-Setup.exe",
                    UPDATE_REPO, tag, tag
                ),
                sha256: String::new(),
            }],
        };
        let path = download_update(&info).expect("download");
        assert!(path.is_file());
        let _ = fs::remove_file(path);
    }
}