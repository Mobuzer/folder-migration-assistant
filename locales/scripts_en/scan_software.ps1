param([string]$IconDir = '')
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
try { Add-Type -AssemblyName System.Drawing -ErrorAction Stop } catch {}
try {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class FolderMigrationIconNative {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern int SHDefExtractIconW(string iconFile, int index, uint flags, out IntPtr large, out IntPtr small, uint size);
    [DllImport("user32.dll")]
    public static extern bool DestroyIcon(IntPtr hIcon);
}
"@ -ErrorAction Stop
} catch {}

$items = New-Object System.Collections.ArrayList
$seen = @{}
$knownDirs = New-Object System.Collections.ArrayList
$script:iconCache = @{}
$script:iconCacheVersion = '2'

if ([string]::IsNullOrWhiteSpace($IconDir)) {
    $localBase = $env:LOCALAPPDATA
    if ([string]::IsNullOrWhiteSpace($localBase)) { $localBase = [Environment]::GetFolderPath('LocalApplicationData') }
    if (-not [string]::IsNullOrWhiteSpace($localBase)) { $IconDir = Join-Path $localBase 'FolderMigrationAssistant\software_icons' }
}
if (-not [string]::IsNullOrWhiteSpace($IconDir)) {
    try { if (-not (Test-Path -LiteralPath $IconDir)) { New-Item -ItemType Directory -Path $IconDir -Force | Out-Null } } catch {}
    try {
        $marker = Join-Path $IconDir '.cache_version'
        $cur = ''
        if (Test-Path -LiteralPath $marker) { $cur = (Get-Content -LiteralPath $marker -Raw).Trim() }
        if ($cur -ne $script:iconCacheVersion) {
            Get-ChildItem -LiteralPath $IconDir -File -Filter '*.png' | Remove-Item -Force
            Set-Content -LiteralPath $marker -Value $script:iconCacheVersion -Encoding ASCII
        }
    } catch {}
}

function Resolve-IconSourcePath([string]$s) {
    if ([string]::IsNullOrWhiteSpace($s)) { return '' }
    $t = $s.Trim()
    try { $t = [Environment]::ExpandEnvironmentVariables($t) } catch {}
    if ($t.StartsWith('"')) {
        $end = $t.IndexOf('"', 1)
        if ($end -gt 1) { $t = $t.Substring(1, $end - 1) }
    } else {
        $m = [regex]::Match($t, '^(.*?\.(exe|ico|dll|cpl|scr|msi|png))(?:\s*,\s*-?\d+)?$', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
        if ($m.Success) {
            $t = $m.Groups[1].Value
        } else {
            $idx = $t.LastIndexOf(',')
            if ($idx -gt 1 -and $t.Substring($idx + 1).Trim() -match '^-?\d+$') { $t = $t.Substring(0, $idx) }
        }
    }
    $t = $t.Trim().Trim('"').Trim()
    if ([string]::IsNullOrWhiteSpace($t)) { return '' }
    if (-not (Test-Path -LiteralPath $t -PathType Leaf)) { return '' }
    return $t
}

function Find-IconExeInDir([string]$dir, [string]$name) {
    if ([string]::IsNullOrWhiteSpace($dir) -or -not (Test-Path -LiteralPath $dir -PathType Container)) { return '' }
    $candidates = New-Object System.Collections.ArrayList
    foreach ($f in (Get-ChildItem -LiteralPath $dir -File -Filter '*.exe' -ErrorAction SilentlyContinue)) {
        if ($f.Name -match '^(unins|uninstall|setup|update|updater|crash|helper|repair|vcredist|redist)') { continue }
        [void]$candidates.Add($f)
    }
    if ($candidates.Count -eq 0) { return '' }
    $lowName = ([string]$name).ToLowerInvariant()
    foreach ($c in $candidates) {
        $base = [System.IO.Path]::GetFileNameWithoutExtension($c.Name).ToLowerInvariant()
        if ($base.Length -ge 2 -and ($lowName.Contains($base) -or $base.Contains($lowName))) { return $c.FullName }
    }
    return $candidates[0].FullName
}

function Find-IconInSubdirs([string]$dir, [string]$name) {
    if ([string]::IsNullOrWhiteSpace($dir) -or -not (Test-Path -LiteralPath $dir -PathType Container)) { return '' }
    $lowName = ([string]$name).ToLowerInvariant()
    $tokens = @($lowName -split '[^a-z0-9]+' | Where-Object { $_.Length -ge 3 } | Select-Object -Unique)
    $best = ''
    $bestScore = -1
    $count = 0
    foreach ($f in (Get-ChildItem -LiteralPath $dir -Recurse -Depth 2 -File -ErrorAction SilentlyContinue)) {
        $ext = $f.Extension.ToLowerInvariant()
        if ($ext -ne '.ico' -and $ext -ne '.exe') { continue }
        $base = [System.IO.Path]::GetFileNameWithoutExtension($f.Name).ToLowerInvariant()
        if ($base -match '^(unins|uninstall|setup|update|updater|crash|helper|repair|vcredist|redist)') { continue }
        $score = 0
        if ($ext -eq '.ico') { $score += 1 }
        foreach ($tok in $tokens) { if ($base.Contains($tok)) { $score += 3 } }
        if ($score -gt $bestScore) { $bestScore = $score; $best = $f.FullName }
        $count++
        if ($count -ge 1500) { break }
    }
    return $best
}

function Get-IconBitmap([string]$src) {
    if ([System.IO.Path]::GetExtension($src).ToLowerInvariant() -eq '.ico') {
        # Windows PowerShell 5.1 System.Drawing.Icon can pick the wrong frame or corrupt multi-frame ICO files, so prefer the system icon API.
        $large = [IntPtr]::Zero
        $small = [IntPtr]::Zero
        try {
            $hr = [FolderMigrationIconNative]::SHDefExtractIconW($src, 0, 0, [ref]$large, [ref]$small, 32)
            if ($hr -eq 0 -and $large -ne [IntPtr]::Zero) {
                $ic = [System.Drawing.Icon]::FromHandle($large)
                $bmp = $ic.ToBitmap()
                $ic.Dispose()
                return $bmp
            }
        } catch {} finally {
            if ($small -ne [IntPtr]::Zero) { try { [FolderMigrationIconNative]::DestroyIcon($small) | Out-Null } catch {} }
            if ($large -ne [IntPtr]::Zero) { try { [FolderMigrationIconNative]::DestroyIcon($large) | Out-Null } catch {} }
        }
        $ic = New-Object System.Drawing.Icon($src, 32, 32)
        if ($null -eq $ic) { return $null }
        $bmp = $ic.ToBitmap()
        $ic.Dispose()
        return $bmp
    }
    $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($src)
    if ($null -eq $icon) { return $null }
    $bmp = $icon.ToBitmap()
    $icon.Dispose()
    return $bmp
}

function Get-SoftwareIconPath([string]$source, [string]$dir, [string]$name) {
    if ([string]::IsNullOrWhiteSpace($IconDir)) { return '' }
    $src = Resolve-IconSourcePath $source
    if ([string]::IsNullOrWhiteSpace($src)) { $src = Find-IconExeInDir $dir $name }
    if ([string]::IsNullOrWhiteSpace($src)) { $src = Find-IconInSubdirs $dir $name }
    if ([string]::IsNullOrWhiteSpace($src)) { return '' }
    $key = $src.ToLowerInvariant()
    if ($script:iconCache.ContainsKey($key)) { return [string]$script:iconCache[$key] }
    $outPath = ''
    try {
        $bmp = Get-IconBitmap $src
        if ($null -ne $bmp) {
            $sha = [System.Security.Cryptography.SHA256]::Create()
            $hashBytes = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($key))
            $sha.Dispose()
            $hash = ($hashBytes | ForEach-Object { $_.ToString('x2') }) -join ''
            $outPath = Join-Path $IconDir ($hash.Substring(0, 20) + '.png')
            if (-not (Test-Path -LiteralPath $outPath)) {
                $bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
            }
            $bmp.Dispose()
        }
    } catch { $outPath = '' }
    $script:iconCache[$key] = $outPath
    return $outPath
}

function Clean-Text([string]$s) {
    if ($null -eq $s) { return '' }
    return $s.Trim()
}

function Resolve-ExistingDir([string]$s) {
    if ([string]::IsNullOrWhiteSpace($s)) { return '' }
    $d = $s.Trim()
    try { $d = [Environment]::ExpandEnvironmentVariables($d) } catch {}
    $d = $d.Trim().Trim('"').Trim()
    if ([string]::IsNullOrWhiteSpace($d)) { return '' }
    if ($d -notmatch '^[A-Za-z]:\\') { return '' }
    $d = $d.TrimEnd('\')
    if ($d.Length -le 2) { return '' }
    if (-not (Test-Path -LiteralPath $d -PathType Container)) { return '' }
    try { $d = (Get-Item -LiteralPath $d).FullName.TrimEnd('\') } catch {}
    $low = $d.ToLowerInvariant()
    if ($low -match '^[a-z]:\\(windows|program files|program files \(x86\)|programdata|users|system volume information|recovery)$') { return '' }
    if ($low -match '^[a-z]:\\windows\\(installer|system32|syswow64|winsxs|temp)(\\|$)') { return '' }
    if ($low -match '^[a-z]:\\programdata\\package cache(\\|$)') { return '' }
    return $d
}

function Get-DirFromExeText([string]$s, [bool]$onlyUninstaller = $false) {
    if ([string]::IsNullOrWhiteSpace($s)) { return '' }
    $t = $s.Trim()
    if ($t.StartsWith('"')) {
        $end = $t.IndexOf('"', 1)
        if ($end -gt 1) { $t = $t.Substring(1, $end - 1) }
    } else {
        # Strip unquoted arguments after .exe
        $m = [regex]::Match($t, '^(.*?\.exe)(\s|$)', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
        if ($m.Success) { $t = $m.Groups[1].Value }
        else {
            $idx = $t.IndexOf(',')
            if ($idx -gt 0) { $t = $t.Substring(0, $idx) }
        }
    }
    try { $t = [Environment]::ExpandEnvironmentVariables($t) } catch {}
    $t = $t.Trim().Trim('"').Trim()
    if ($t -notmatch '^[A-Za-z]:\\') { return '' }
    if ([System.IO.Path]::GetExtension($t).ToLowerInvariant() -ne '.exe') { return '' }
    if (-not (Test-Path -LiteralPath $t -PathType Leaf)) { return '' }
    $exe = [System.IO.Path]::GetFileName($t).ToLowerInvariant()
    if ($exe -eq 'msiexec.exe') { return '' }
    if ($onlyUninstaller -and ($exe -notmatch '^unins')) { return '' }
    $parent = Split-Path -Parent $t
    return Resolve-ExistingDir $parent
}

function Add-Software([string]$name, [string]$version, [string]$publisher, [string]$dir, [string]$source, [bool]$installed, [string]$iconSource = '') {
    $name = Clean-Text $name
    if ([string]::IsNullOrWhiteSpace($name)) { return }
    $dir = Resolve-ExistingDir $dir
    if ([string]::IsNullOrWhiteSpace($dir)) { return }
    $lowName = $name.ToLowerInvariant()
    if ($lowName -match '^(kb\d+|security update|update for |hotfix for )') { return }
    if ($lowName -match 'visual c\+\+.*redistributable' -and [string]::IsNullOrWhiteSpace($version)) { return }
    $key = $lowName + '|' + $dir.ToLowerInvariant()
    if ($seen.ContainsKey($key)) { return }
    $seen[$key] = $true
    if (-not $knownDirs.Contains($dir.ToLowerInvariant())) { [void]$knownDirs.Add($dir.ToLowerInvariant()) }
    $icon = Get-SoftwareIconPath $iconSource $dir $name
    [void]$items.Add([ordered]@{
        name = $name
        version = (Clean-Text $version)
        publisher = (Clean-Text $publisher)
        dir = $dir
        source = $source
        installed = [bool]$installed
        icon = $icon
    })
}

# 1) Registry uninstall entries (installed software)
$regRoots = @(
    @{ Path = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'; Hive = 'HKLM' },
    @{ Path = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'; Hive = 'HKLM' },
    @{ Path = 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'; Hive = 'HKCU' }
)
foreach ($root in $regRoots) {
    $keys = Get-ChildItem -LiteralPath $root.Path -ErrorAction SilentlyContinue
    foreach ($k in $keys) {
        $p = Get-ItemProperty -LiteralPath $k.PSPath -ErrorAction SilentlyContinue
        if ($null -eq $p) { continue }
        if ([string]::IsNullOrWhiteSpace($p.DisplayName)) { continue }
        if ($p.SystemComponent -eq 1) { continue }
        if (-not [string]::IsNullOrWhiteSpace($p.ParentKeyName)) { continue }
        if (-not [string]::IsNullOrWhiteSpace($p.ReleaseType) -and ($p.ReleaseType -match 'Update|Hotfix|Security')) { continue }
        $displayIcon = [string]$p.DisplayIcon
        $dir = Resolve-ExistingDir ([string]$p.InstallLocation)
        if ([string]::IsNullOrWhiteSpace($dir)) { $dir = Get-DirFromExeText $displayIcon }
        if ([string]::IsNullOrWhiteSpace($dir)) { $dir = Get-DirFromExeText ([string]$p.UninstallString) $true }
        if ([string]::IsNullOrWhiteSpace($dir)) { continue }
        Add-Software ([string]$p.DisplayName) ([string]$p.DisplayVersion) ([string]$p.Publisher) $dir 'Uninstall Registry' $true $displayIcon
    }
}

# 2) Start menu shortcuts (portable/shortcut-launched software not already known)
$shortcutRoots = New-Object System.Collections.ArrayList
$commonMenu = [Environment]::GetFolderPath('CommonStartMenu')
$userMenu = [Environment]::GetFolderPath('StartMenu')
foreach ($m in @($commonMenu, $userMenu)) {
    if (-not [string]::IsNullOrWhiteSpace($m)) {
        $p = Join-Path $m 'Programs'
        if (Test-Path -LiteralPath $p -PathType Container) { [void]$shortcutRoots.Add($p) }
    }
}
$shell = $null
try { $shell = New-Object -ComObject WScript.Shell } catch {}
if ($null -ne $shell) {
    $links = New-Object System.Collections.ArrayList
    foreach ($sr in $shortcutRoots) {
        Get-ChildItem -LiteralPath $sr -Filter '*.lnk' -Recurse -ErrorAction SilentlyContinue | ForEach-Object { [void]$links.Add($_) }
    }
    foreach ($lnk in $links) {
        $target = ''
        try {
            $sc = $shell.CreateShortcut($lnk.FullName)
            $target = [string]$sc.TargetPath
        } catch { continue }
        if ([string]::IsNullOrWhiteSpace($target)) { continue }
        try { $target = [Environment]::ExpandEnvironmentVariables($target) } catch {}
        if ($target -notmatch '^[A-Za-z]:\\') { continue }
        if ([System.IO.Path]::GetExtension($target).ToLowerInvariant() -ne '.exe') { continue }
        if (-not (Test-Path -LiteralPath $target -PathType Leaf)) { continue }
        $exeName = [System.IO.Path]::GetFileName($target).ToLowerInvariant()
        if ($exeName -match 'unins|uninstall|setup|update|crash|helper|\u5378\u8f7d') { continue }
        $dir = Resolve-ExistingDir (Split-Path -Parent $target)
        if ([string]::IsNullOrWhiteSpace($dir)) { continue }
        $lowDir = $dir.ToLowerInvariant()
        $covered = $false
        foreach ($kd in $knownDirs) {
            if ($lowDir -eq $kd -or $lowDir.StartsWith($kd + '\')) { $covered = $true; break }
        }
        if ($covered) { continue }
        $name = [System.IO.Path]::GetFileNameWithoutExtension($lnk.Name)
        if ($name -match '^(uninstall|\u5378\u8f7d|\u5378\u8f09)') { continue }
        # An uninstaller in the target folder means it behaves like an installed app: protect it and disallow automatic migration.
        $hasUninstaller = $false
        try {
            $marker = Get-ChildItem -LiteralPath $dir -File -ErrorAction SilentlyContinue |
                Where-Object { $_.Name -match '^(unins|uninstall|\u5378\u8f7d)' } |
                Select-Object -First 1
            if ($null -ne $marker) { $hasUninstaller = $true }
        } catch {}
        # Apps under Program Files / Windows / ProgramData are treated as installed apps (those locations are protected anyway).
        if (-not $hasUninstaller) {
            foreach ($envName in @('ProgramFiles', 'ProgramFiles(x86)', 'ProgramData', 'WINDIR')) {
                $root = [Environment]::GetEnvironmentVariable($envName)
                if ([string]::IsNullOrWhiteSpace($root)) { continue }
                $rootLow = $root.TrimEnd('\').ToLowerInvariant()
                if ($lowDir -eq $rootLow -or $lowDir.StartsWith($rootLow + '\')) { $hasUninstaller = $true; break }
            }
        }
        Add-Software $name '' '' $dir 'Start Menu Shortcut' $hasUninstaller $target
    }
}

$result = [ordered]@{ items = @($items) }
$json = $result | ConvertTo-Json -Depth 4 -Compress
[Console]::Out.Write($json)