# Adds or removes the Sumi install directory ($env:SUMI_DIR) in the user
# PATH. Run by the NSIS installer and uninstaller (sumi.nsi):
#   powershell -NoProfile -ExecutionPolicy Bypass -File path.ps1 add|remove
# The registry value keeps its kind (REG_EXPAND_SZ stays unexpanded).
param([Parameter(Mandatory = $true)][ValidateSet('add', 'remove')][string]$Action)

$ErrorActionPreference = 'Stop'
$dir = $env:SUMI_DIR
if ([string]::IsNullOrWhiteSpace($dir)) { exit 1 }
$dir = $dir.TrimEnd('\')

$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
if ($null -eq $key) { $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment') }
try {
    $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
    $raw = ''
    if ($key.GetValueNames() -contains 'Path') {
        $kind = $key.GetValueKind('Path')
        $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    }
    $entries = @($raw -split ';' | Where-Object { $_ -ne '' })
    $kept = @($entries | Where-Object { $_.TrimEnd('\') -ine $dir })
    if ($Action -eq 'add') {
        if ($kept.Count -ne $entries.Count) { exit 0 }
        $kept += $dir
    }
    $value = $kept -join ';'
    if ($value -ceq ($entries -join ';')) { exit 0 }
    if ($value -eq '') {
        $key.DeleteValue('Path', $false)
    } else {
        $key.SetValue('Path', $value, $kind)
    }
} finally {
    $key.Close()
}
