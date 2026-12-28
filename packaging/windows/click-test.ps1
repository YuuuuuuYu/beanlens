# Clicks the Run button in the title bar with a real mouse and checks that something ran.
# The project is a stand-in: its gradlew.bat only leaves a note.
param([Parameter(Mandatory)][string]$App)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Mouse {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
}
'@
[Mouse]::SetProcessDPIAware() | Out-Null

$root = Join-Path ([IO.Path]::GetTempPath()) 'my shop'
Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue
$src = Join-Path $root 'src\main\java\com\shop'
New-Item -ItemType Directory $src | Out-Null
Set-Content (Join-Path $root 'settings.gradle') ''
Set-Content (Join-Path $root 'build.gradle') ''
Set-Content (Join-Path $root 'gradlew.bat') "@echo off`r`necho %* > `"%~dp0ran.txt`"`r`necho hello from gradlew"
Set-Content (Join-Path $src 'ShopApplication.java') @'
package com.shop;
@SpringBootApplication
public class ShopApplication { public static void main(String[] a) {} }
'@
$note = Join-Path $root 'ran.txt'

$env:BEANLENS_LANG = 'en'
$p = Start-Process $App -ArgumentList "`"$root`"" -PassThru
try {
    $button = $null
    foreach ($i in 1..60) {
        Start-Sleep -Milliseconds 500
        $p.Refresh()
        if ($p.HasExited) { throw 'the app closed' }
        if ($p.MainWindowHandle -eq 0) { continue }
        $window = [Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
        $named = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), 'Run'
        # The empty command pane has a Run button too. The one in the title bar is the highest.
        $all = @($window.FindAll([Windows.Automation.TreeScope]::Descendants, $named) | Where-Object { -not $_.Current.BoundingRectangle.IsEmpty })
        if ($all.Count) { $button = $all | Sort-Object { $_.Current.BoundingRectangle.Top } | Select-Object -First 1; break }
    }
    if (-not $button) { throw 'no Run button was found' }
    $at = $button.Current.BoundingRectangle
    Write-Host "Run button at $at"
    [Mouse]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    $x = [int]($at.Left + $at.Width / 2); $y = [int]($at.Top + $at.Height / 2)
    [Mouse]::SetCursorPos($x, $y) | Out-Null
    Start-Sleep -Milliseconds 500
    [Mouse]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Mouse]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    foreach ($i in 1..40) { if (Test-Path $note) { break }; Start-Sleep -Milliseconds 500 }
    if (-not (Test-Path $note)) { throw 'clicking Run did nothing' }
    Write-Host "Ran: gradlew.bat $(Get-Content $note)"
} finally {
    Stop-Process $p -Force -ErrorAction SilentlyContinue
}
