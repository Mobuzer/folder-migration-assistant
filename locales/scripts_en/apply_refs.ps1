param([Parameter(Mandatory=$true)][string]$InputJson)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$result = [ordered]@{ ok = $false; message = ''; done = @() }
try {
    $raw = [System.IO.File]::ReadAllText($InputJson, [System.Text.Encoding]::UTF8)
    $data = $raw | ConvertFrom-Json
    $old = [string]$data.old
    $new = [string]$data.new
    $oldSlash = $old.Replace('\', '/')
    $newSlash = $new.Replace('\', '/')

    $boundary = '(?![A-Za-z0-9_\-\:])'
    $prefix = '(?<![A-Za-z0-9_\-\:])'
    $pattern = $prefix + [regex]::Escape($old) + $boundary
    $patternSlash = $prefix + [regex]::Escape($oldSlash) + $boundary
    function Replace-Path([string]$text) {
        if ([string]::IsNullOrEmpty($text)) { return $text }
        $r = [regex]::Replace($text, $pattern, { param($m) $new }, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
        if ($oldSlash -ne $old) {
            $r = [regex]::Replace($r, $patternSlash, { param($m) $newSlash }, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
        }
        return $r
    }

    $shell = $null
    $envHelperLoaded = $false
    foreach ($act in $data.actions) {
        switch ([string]$act.type) {
            'shortcut' {
                if ($null -eq $shell) { $shell = New-Object -ComObject WScript.Shell }
                $sc = $shell.CreateShortcut([string]$act.path)
                $oldTarget = [string]$sc.TargetPath
                $oldArgs = [string]$sc.Arguments
                $oldWork = [string]$sc.WorkingDirectory
                $newTarget = Replace-Path $oldTarget
                $newArgs = Replace-Path $oldArgs
                $newWork = Replace-Path $oldWork
                if ($newTarget -cne $oldTarget -or $newArgs -cne $oldArgs -or $newWork -cne $oldWork) {
                    $sc.TargetPath = $newTarget
                    $sc.Arguments = $newArgs
                    $sc.WorkingDirectory = $newWork
                    $sc.Save()
                    $result.done += [string]$act.path
                }
            }
            'registry' {
                $hive = [string]$act.hive
                if ($hive -eq 'HKCU') { $base = [Microsoft.Win32.Registry]::CurrentUser }
                elseif ($hive -eq 'HKLM') { $base = [Microsoft.Win32.Registry]::LocalMachine }
                else { throw "Unsupported registry hive: $hive" }
                $key = $base.OpenSubKey([string]$act.key, $true)
                if ($null -eq $key) { throw "Cannot open registry key: $hive\$($act.key)" }
                try {
                    $kind = [Microsoft.Win32.RegistryValueKind]::String
                    if ([string]$act.value_kind -eq 'ExpandString') { $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString }
                    # new_data is already computed with exact path boundaries on the Rust side.
                    $newData = [string]$act.new_data
                    $key.SetValue([string]$act.value_name, $newData, $kind)
                    $result.done += "$hive\$($act.key)\$($act.value_name)"
                } finally { $key.Close() }
            }
            'env' {
                $scope = [string]$act.scope
                if ($scope -ne 'User' -and $scope -ne 'Machine') { throw "Unsupported environment variable scope: $scope" }
                $newData = [string]$act.new_data
                $hiveKey = if ($scope -eq 'User') { 'Environment' } else { 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment' }
                $base = if ($scope -eq 'User') { [Microsoft.Win32.Registry]::CurrentUser } else { [Microsoft.Win32.Registry]::LocalMachine }
                $key = $base.OpenSubKey($hiveKey, $true)
                if ($null -eq $key) { throw "Cannot open environment variable registry key: $scope\$hiveKey" }
                try {
                    $kind = [Microsoft.Win32.RegistryValueKind]::String
                    if ([string]$act.value_kind -eq 'ExpandString') { $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString }
                    $key.SetValue([string]$act.name, $newData, $kind)
                } finally { $key.Close() }
                if (-not $envHelperLoaded) {
                    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class FmaEnvNotify {
    [DllImport("user32.dll", CharSet = CharSet.Auto)]
    public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
    public static void Broadcast() {
        UIntPtr result;
        SendMessageTimeout(new IntPtr(0xffff), 0x001A, UIntPtr.Zero, "Environment", 0x0002, 5000, out result);
    }
}
'@
                    $envHelperLoaded = $true
                }
                [FmaEnvNotify]::Broadcast() | Out-Null
                $result.done += "Environment variable($scope) $($act.name)"
            }
            default { throw "Unknown action type: $($act.type)" }
        }
    }
    $result.ok = $true
    $result.message = 'ok'
} catch {
    $result.ok = $false
    $result.message = $_.Exception.Message
}
[Console]::Out.Write(($result | ConvertTo-Json -Depth 6 -Compress))