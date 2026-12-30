param([Parameter(Mandatory=$true)][string]$Path)
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$isAdmin = $false
try {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
} catch {}

$old = $Path.TrimEnd('\')
if ($old.EndsWith(':')) { $old = $old + '\' }
$needle = $old

function Test-BoundaryChar([char]$c) {
    $n = [int]$c
    # Match the Rust replacement rule: letters, digits, underscore, hyphen and
    # colon belong to the same name, so a path ending here is only a prefix.
    if (($n -ge 48 -and $n -le 57) -or ($n -ge 65 -and $n -le 90) -or ($n -ge 97 -and $n -le 122) -or $n -eq 95 -or $n -eq 45 -or $n -eq 58) {
        return $false
    }
    return $true
}

function Test-Match([string]$text) {
    if ([string]::IsNullOrEmpty($text) -or [string]::IsNullOrEmpty($needle)) { return $false }
    $variants = @($needle)
    if ($needle.Contains('\')) {
        $slash = $needle.Replace('\', '/')
        if ($slash -ne $needle) { $variants += $slash }
    }
    foreach ($v in $variants) {
        $start = 0
        while ($start -le $text.Length - $v.Length) {
            $idx = $text.IndexOf($v, $start, [System.StringComparison]::OrdinalIgnoreCase)
            if ($idx -lt 0) { break }
            $prevOk = ($idx -eq 0) -or (Test-BoundaryChar $text[$idx - 1])
            $nextPos = $idx + $v.Length
            $nextOk = ($nextPos -ge $text.Length) -or (Test-BoundaryChar $text[$nextPos])
            if ($prevOk -and $nextOk) { return $true }
            $start = $idx + 1
        }
    }
    return $false
}

$items = New-Object System.Collections.ArrayList

function Add-Ref($kind, $source, $snippet, $auto, $meta) {
    if ($null -eq $snippet) { $snippet = '' }
    if ($snippet.Length -gt 360) { $snippet = $snippet.Substring(0, 360) + '…' }
    [void]$items.Add([ordered]@{
        kind = $kind
        source = $source
        snippet = $snippet
        auto = [bool]$auto
        meta = $meta
    })
}

$skipNames = @('Classes', 'Policies', 'Windows Defender', 'WindowsUpdate', 'MuiCache', 'ExplorerStartupLogs', 'CloudStore', 'UserAssist', 'RecentDocs', 'TypedPaths')

function Test-CanWriteRegKey($hive, $subPath) {
    try {
        $base = $null
        if ($hive -eq 'HKCU') { $base = [Microsoft.Win32.Registry]::CurrentUser }
        elseif ($hive -eq 'HKLM') { $base = [Microsoft.Win32.Registry]::LocalMachine }
        if ($null -eq $base) { return $false }
        $test = $base.OpenSubKey($subPath, $true)
        if ($null -eq $test) { return $false }
        $test.Close()
        return $true
    } catch { return $false }
}

function Scan-RegKey($key, $hive, $subPath, $depth) {
    if ($null -eq $key -or $depth -gt 4) { return }
    $names = $key.GetValueNames()
    foreach ($name in $names) {
        $kind = $key.GetValueKind($name)
        if ($kind -ne [Microsoft.Win32.RegistryValueKind]::String -and $kind -ne [Microsoft.Win32.RegistryValueKind]::ExpandString) { continue }
        $data = $key.GetValue($name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        if ($data -is [string] -and (Test-Match $data)) {
            $valueKind = if ($kind -eq [Microsoft.Win32.RegistryValueKind]::ExpandString) { 'ExpandString' } else { 'String' }
            $envScope = ''
            if ($hive -eq 'HKCU' -and $subPath -eq 'Environment') { $envScope = 'User' }
            elseif ($hive -eq 'HKLM' -and $subPath -eq 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment') { $envScope = 'Machine' }
            if ($envScope) {
                $envAuto = ($envScope -eq 'User') -or $isAdmin
                Add-Ref 'Environment Variable' "Environment Variable ($envScope) $name" $data $envAuto ([ordered]@{
                    type = 'env'; scope = $envScope; name = $name; value_kind = $valueKind; old_data = $data
                })
            } else {
                $label = if ([string]::IsNullOrEmpty($name)) { '(Default)' } else { $name }
                $src = if ([string]::IsNullOrEmpty($subPath)) { "$hive\$label" } else { "$hive\$subPath\$label" }
                $canWrite = Test-CanWriteRegKey $hive $subPath
                Add-Ref 'Registry' $src $data $canWrite ([ordered]@{
                    type = 'registry'; hive = $hive; key = $subPath; value_name = $name;
                    value_kind = $valueKind;
                    old_data = $data
                })
            }
        }
    }
    foreach ($sub in $key.GetSubKeyNames()) {
        if ($skipNames -contains $sub) { continue }
        if ($depth -ge 4) { continue }
        $child = $key.OpenSubKey($sub, $false)
        if ($null -ne $child) {
            $newPath = if ([string]::IsNullOrEmpty($subPath)) { $sub } else { "$subPath\$sub" }
            Scan-RegKey $child $hive $newPath ($depth + 1)
            $child.Close()
        }
    }
}

# HKCU
try {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software', $false)
    if ($null -ne $k) { Scan-RegKey $k 'HKCU' 'Software' 0; $k.Close() }
} catch {}
try {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $false)
    if ($null -ne $k) { Scan-RegKey $k 'HKCU' 'Environment' 0; $k.Close() }
} catch {}
# HKLM
try {
    $k = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('Software', $false)
    if ($null -ne $k) { Scan-RegKey $k 'HKLM' 'Software' 0; $k.Close() }
} catch {}
try {
    $k = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Control\Session Manager\Environment', $false)
    if ($null -ne $k) { Scan-RegKey $k 'HKLM' 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment' 0; $k.Close() }
} catch {}

# Environment variables (user/machine), avoid duplicates with already-found registry values
try {
    foreach ($scope in @('User', 'Machine')) {
        $vars = [Environment]::GetEnvironmentVariables($scope)
        foreach ($name in $vars.Keys) {
            $val = [string]$vars[$name]
            if (Test-Match $val) {
                $src = "Environment Variable ($scope) $name"
                $dup = $false
                foreach ($it in $items) {
                    if ($it.meta.type -eq 'env' -and $it.meta.scope -eq $scope -and $it.meta.name -eq $name) { $dup = $true; break }
                }
                if (-not $dup) {
                    $envAuto = ($scope -eq 'User') -or $isAdmin
                    Add-Ref 'Environment Variable' $src $val $envAuto ([ordered]@{
                        type = 'env'; scope = $scope; name = $name; value_kind = 'String'; old_data = $val
                    })
                }
            }
        }
    }
} catch {}

# Shortcuts
$shell = New-Object -ComObject WScript.Shell
$lnkRoots = New-Object System.Collections.ArrayList
foreach ($f in @(
    [Environment]::GetFolderPath('Desktop'),
    [Environment]::GetFolderPath('CommonDesktopDirectory'),
    [Environment]::GetFolderPath('StartMenu'),
    [Environment]::GetFolderPath('CommonStartMenu'),
    [Environment]::GetFolderPath('Startup'),
    [Environment]::GetFolderPath('CommonStartup')
)) {
    if (-not [string]::IsNullOrEmpty($f) -and (Test-Path -LiteralPath $f)) { [void]$lnkRoots.Add($f) }
}
# Taskbar pinned shortcuts live in the user profile rather than the Start Menu.
$pinnedBase = $env:APPDATA
if ([string]::IsNullOrEmpty($pinnedBase)) { $pinnedBase = [Environment]::GetFolderPath('ApplicationData') }
if (-not [string]::IsNullOrEmpty($pinnedBase)) {
    $userPinned = Join-Path $pinnedBase 'Microsoft\Internet Explorer\Quick Launch\User Pinned'
    if (Test-Path -LiteralPath $userPinned) { [void]$lnkRoots.Add($userPinned) }
}

foreach ($root in ($lnkRoots | Select-Object -Unique)) {
    $files = Get-ChildItem -LiteralPath $root -Recurse -Filter '*.lnk' -File -ErrorAction SilentlyContinue
    foreach ($file in $files) {
        try {
            $sc = $shell.CreateShortcut($file.FullName)
            $target = [string]$sc.TargetPath
            $args = [string]$sc.Arguments
            $work = [string]$sc.WorkingDirectory
            if ((Test-Match $target) -or (Test-Match $args) -or (Test-Match $work)) {
                $snip = "Target: $target"
                if ($args) { $snip += " | Arguments: $args" }
                if ($work) { $snip += " | Start in: $work" }
                $writable = $false
                try {
                    $fs = [System.IO.File]::Open($file.FullName, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Write, [System.IO.FileShare]::ReadWrite)
                    $fs.Close()
                    $writable = $true
                } catch {}
                Add-Ref 'Shortcut' $file.FullName $snip $writable ([ordered]@{
                    type = 'shortcut'; path = $file.FullName
                })
            }
        } catch {}
    }
}

# Scheduled tasks (informational only).
# Enumerating System32\Tasks directly is denied for standard users, so use the
# Task Scheduler COM API, which works without elevation for the user's tasks.
try {
    $taskService = New-Object -ComObject Schedule.Service
    $taskService.Connect()
    function Scan-TaskFolder($folder) {
        if ($null -eq $folder) { return }
        try {
            foreach ($task in $folder.GetTasks(1)) {
                try {
                    $xml = $task.Xml
                    if ($xml -and (Test-Match $xml)) {
                        $taskPath = [string]$task.Path
                        Add-Ref 'Scheduled Task' $taskPath 'A scheduled task contains this path. Open Task Scheduler to confirm manually (notify only).' $false ([ordered]@{ type = 'task'; path = $taskPath })
                    }
                } catch {}
            }
        } catch {}
        try {
            foreach ($sub in $folder.GetFolders(0)) { Scan-TaskFolder $sub }
        } catch {}
    }
    Scan-TaskFolder ($taskService.GetFolder('\'))
} catch {}

$out = [ordered]@{ items = @($items) }
$json = $out | ConvertTo-Json -Depth 8 -Compress
[Console]::Out.Write($json)