# Installs, updates and removes the MSI the way people do: over an install made by install.ps1,
# over an older MSI, silently, and by clicking through the dialogs.
param([Parameter(Mandatory)][string]$Msi, [Parameter(Mandatory)][string]$Newer, [Parameter(Mandatory)][string]$Zip)
$ErrorActionPreference = 'Stop'
trap { Write-Host "::error title=MSI test::$_%0A$($_.ScriptStackTrace -replace '\r?\n', '%0A')"; exit 1 }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, IntPtr a, IntPtr b);
}
'@
$Msi, $Newer, $Zip = ($Msi, $Newer, $Zip | ForEach-Object { (Resolve-Path $_).Path })
$env:BEANLENS_ZIP = $Zip
$env:BEANLENS_NO_LAUNCH = 1
$script = Get-Content -Raw (Join-Path $PSScriptRoot '..\..\install.ps1')
$dir = Join-Path $env:LOCALAPPDATA 'Programs\beanlens'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'beanlens.lnk'

function Msiexec([string]$how, [string]$file) {
    $log = Join-Path $env:TEMP 'msi.log'
    $p = Start-Process msiexec.exe -ArgumentList "$how `"$file`" /qn /norestart /l*v `"$log`"" -Wait -PassThru
    if ($p.ExitCode) {
        $why = Select-String -Path $log -Pattern 'Return value 3' -Context 12, 0 | Select-Object -First 1
        throw "msiexec $how ended with $($p.ExitCode): $("$why" -replace '\r?\n', '%0A')"
    }
}
function Entries {
    @(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -eq 'beanlens' })
}
function Installed([string]$version, [bool]$byMsi = $true, [string]$at = $dir) {
    $e = @(Entries)
    if ($e.Count -ne 1) { throw "$($e.Count) entries in the app list: $($e | ForEach-Object { "$($_.PSPath -replace '.*::') $($_.DisplayVersion)" })" }
    if ($e[0].DisplayVersion -ne $version) { throw "the app list says $($e[0].DisplayVersion), not $version" }
    if ([bool]$e[0].WindowsInstaller -ne $byMsi) { throw "installed by the wrong installer" }
    if ((Test-Path "$at\uninstall.ps1") -eq $byMsi) { throw 'uninstall.ps1 should be there only for the script' }
    Write-Host "$($e[0].PSPath -replace '.*::')"
    & "$at\beanlens.exe" --version | Write-Host
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
    if (-not (Test-Path $menu) -or $link.WorkingDirectory.TrimEnd('\') -ne $env:USERPROFILE) { throw "bad shortcut: '$($link.WorkingDirectory)'" }
}
function Gone([string]$at = $dir) {
    foreach ($p in $at, $menu, 'HKCU:\Software\beanlens') { if (Test-Path $p) { throw "left behind: $p" } }
    if (Entries) { throw 'still in the app list' }
}
function Close-App { Get-Process beanlens-app -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2 }

$version = (Get-Item (Get-ChildItem smoke -Recurse -Filter beanlens-app.exe | Select-Object -First 1).FullName).VersionInfo.ProductVersion
Close-App
# Bit 8 of the word count (property 15) says that no administrator rights are needed.
$com = New-Object -ComObject WindowsInstaller.Installer
$info = $com.GetType().InvokeMember('SummaryInformation', 'GetProperty', $null, $com, @($Msi, 0))
$words = $info.GetType().InvokeMember('Property', 'GetProperty', $null, $info, @(15))
if (-not ($words -band 8)) { throw "the installer asks for administrator rights (word count $words)" }
[Runtime.InteropServices.Marshal]::FinalReleaseComObject($info) | Out-Null
Invoke-Expression $script; Installed $version $false
Msiexec /i $Msi; Installed $version                    # takes over from the script
Msiexec /i $Msi; Installed $version                    # the same version again
Invoke-Expression $script; Installed $version $false   # and the script takes over from the MSI
Msiexec /i $Msi; Installed $version
Start-Process explorer.exe "`"$menu`""
Start-Sleep 12
if (-not (Get-Process beanlens-app -ErrorAction SilentlyContinue)) { throw 'the shortcut did not open the app' }
Close-App
Msiexec /i $Newer; Installed '99.0.0'                  # an update leaves one entry
Msiexec /x $Newer; Gone

# The dialogs: another folder, and the app opens at the end.
$other = Join-Path $env:LOCALAPPDATA 'my beanlens'
$setup = Start-Process msiexec.exe -ArgumentList "/i `"$Msi`" INSTALLFOLDER=`"$other`"" -PassThru
$all = [Windows.Automation.AutomationElement]::RootElement
function Press([string]$name) {
    $like = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ClassNameProperty), 'MsiDialogCloseClass'
    foreach ($i in 1..60) {
        Start-Sleep -Milliseconds 500
        foreach ($w in $all.FindAll([Windows.Automation.TreeScope]::Children, $like)) {
            $b = $w.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) |
                Where-Object { ($_.Current.Name -replace '&') -eq $name -and $_.Current.IsEnabled -and $_.Current.ClassName -eq 'Button' } | Select-Object -First 1
            if ($b) {
                Write-Host "$name"
                [Win]::PostMessage([IntPtr]$b.Current.NativeWindowHandle, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # BM_CLICK
                Start-Sleep 1
                return
            }
        }
    }
    $seen = $all.FindAll([Windows.Automation.TreeScope]::Children, $like) | ForEach-Object {
        $_.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } }
    throw "no '$name' button. On screen: $($seen -join ' | ')"
}
'Next', 'Next', 'Install', 'Finish' | ForEach-Object { Press $_ }
Start-Sleep 12
$app = Get-Process beanlens-app -ErrorAction SilentlyContinue
if (-not $app) { throw 'the app did not open after Finish' }
if ($app.Path -notlike "$other\*") { throw "opened from $($app.Path)" }
Close-App
Installed $version $true $other
Msiexec /i $Newer; Installed '99.0.0' $true $other     # an update stays in the chosen folder
Msiexec /x $Newer; Gone $other
Write-Host '::notice title=MSI test::install, update, taking over from the script, the dialogs and removal all worked'
