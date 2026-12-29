# Uses the app with a real mouse, the way a person would: open a project that was used in
# IntelliJ, apply its settings, press Run, look at a document and a picture, and at the history.
# The project is a stand-in: its gradlew.bat only leaves a note about how it was called.
param([Parameter(Mandatory)][string]$App)
$ErrorActionPreference = 'Stop'
trap { Write-Host "::error title=Click test::$_"; exit 1 }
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
New-Item -ItemType Directory $src, (Join-Path $root '.idea') | Out-Null
Set-Content (Join-Path $root 'settings.gradle') ''
Set-Content (Join-Path $root 'build.gradle') "ext { javaVersion = '17' }`r`nsourceCompatibility = javaVersion"
Set-Content (Join-Path $root 'gradlew.bat') "@echo off`r`n(echo %* & echo JAVA_HOME=%JAVA_HOME%) > `"%~dp0ran.txt`"`r`necho hello from gradlew"
Set-Content (Join-Path $src 'ShopApplication.java') @'
package com.shop;
@SpringBootApplication
public class ShopApplication { public static void main(String[] a) {} }
'@
Set-Content (Join-Path $root '.idea\misc.xml') '<project version="4"><component name="ProjectRootManager" version="2" languageLevel="JDK_17" project-jdk-name="work jdk" project-jdk-type="JavaSDK" /></project>'
Set-Content (Join-Path $root '.idea\gradle.xml') '<project version="4"><component name="GradleSettings"><option name="offlineMode" value="true" /></component></project>'
Set-Content (Join-Path $root 'README.md') "# Shop`r`n`r`n![dot](dot.png)"
Add-Type -AssemblyName System.Drawing
$dot = New-Object Drawing.Bitmap 40, 20
$dot.Save((Join-Path $root 'dot.png'), [Drawing.Imaging.ImageFormat]::Png)
$dot.Dispose()
$git = { git -C $root -c user.name=t -c user.email=t@t @args; if ($LASTEXITCODE) { throw "git $args" } }
& $git init -q
& $git add -A
& $git commit -q -m 'first commit'
$note = Join-Path $root 'ran.txt'

# A JDK that only IntelliJ knows about: unpacked somewhere, with no JAVA_HOME and not on PATH.
$jdk = 'C:\dev\my jdk'
New-Item -ItemType Directory 'C:\dev' -Force | Out-Null
if (Test-Path $jdk) { (Get-Item $jdk).Delete() }
New-Item -ItemType Junction -Path $jdk -Target $env:JAVA_HOME_17_X64 | Out-Null
$idea = Join-Path $env:APPDATA 'JetBrains\IntelliJIdea2026.1\options'
New-Item -ItemType Directory $idea -Force | Out-Null
Set-Content (Join-Path $idea 'jdk.table.xml') "<application><component name=`"ProjectJdkTable`"><jdk version=`"2`"><name value=`"work jdk`" /><homePath value=`"C:/dev/my jdk`" /></jdk></component></application>"
Get-ChildItem Env: | Where-Object { $_.Name -match 'JAVA|JDK' } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
$env:PATH = ($env:PATH -split ';' | Where-Object { $_ -and -not (Test-Path (Join-Path $_ 'java.exe')) }) -join ';'

$settings = Join-Path $env:APPDATA 'beanlens\settings.json'
Remove-Item $settings -Force -ErrorAction SilentlyContinue

# The command line says the same thing the app will do.
$env:BEANLENS_LANG = 'en'
$cli = Join-Path (Split-Path $App) 'beanlens.exe'
$java = & $cli -C $root java
$java | Write-Host
if (-not ($java -match 'Project Java: 17  \(build.gradle\)')) { throw 'the Java version in build.gradle was not read' }
if (-not ($java -match [regex]::Escape($jdk) + '  \(from the IDE project: work jdk\)')) { throw 'the JDK registered in IntelliJ was not chosen' }
# Without IntelliJ's list, the folder on the drive is still found.
Rename-Item (Join-Path $idea 'jdk.table.xml') 'x.xml'
$java = & $cli -C $root java
Rename-Item (Join-Path $idea 'x.xml') 'jdk.table.xml'
if (-not ($java -match 'JDK to run with: 17\.')) { $java | Write-Host; throw 'a JDK 17 was not found without IntelliJ' }

$p = Start-Process $App -ArgumentList "`"$root`"" -PassThru
function Find-Button([string]$name, [int]$tries = 60) {
    foreach ($i in 1..$tries) {
        Start-Sleep -Milliseconds 500
        $p.Refresh()
        if ($p.HasExited) { throw 'the app closed' }
        if ($p.MainWindowHandle -eq 0) { continue }
        $window = [Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
        $named = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), $name
        # The empty command pane has a Run button too. The one in the title bar is the highest.
        $all = @($window.FindAll([Windows.Automation.TreeScope]::Descendants, $named) | Where-Object { -not $_.Current.BoundingRectangle.IsEmpty })
        if ($all.Count) { return $all | Sort-Object { $_.Current.BoundingRectangle.Top } | Select-Object -First 1 }
    }
    throw "no '$name' button was found"
}
function Click-Button([string]$name) {
    $at = (Find-Button $name).Current.BoundingRectangle
    Write-Host "$name at $at"
    [Mouse]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    [Mouse]::SetCursorPos([int]($at.Left + $at.Width / 2), [int]($at.Top + $at.Height / 2)) | Out-Null
    Start-Sleep -Milliseconds 500
    [Mouse]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Mouse]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 800
}
try {
    Click-Button 'Apply'
    $s = Get-Content -Raw $settings | ConvertFrom-Json
    if (@($s.jdk.PSObject.Properties.Value) -notcontains 'C:/dev/my jdk' -and @($s.jdk.PSObject.Properties.Value) -notcontains $jdk) { throw "the JDK was not kept: $($s.jdk | ConvertTo-Json)" }

    Click-Button 'Run'
    foreach ($i in 1..40) { if (Test-Path $note) { break }; Start-Sleep -Milliseconds 500 }
    if (-not (Test-Path $note)) { throw 'clicking Run did nothing' }
    Start-Sleep 1
    $ran = Get-Content -Raw $note
    Write-Host "Ran: gradlew.bat $ran"
    if ($ran -notmatch '--offline') { throw 'the Gradle setting from IntelliJ was not used' }
    if ($ran -notmatch 'JAVA_HOME=C:[\\/]dev[\\/]my jdk') { throw 'the run did not use the JDK from IntelliJ' }

    # Drag the runs panel to the bottom edge of the window.
    $from = (Find-Button 'Move Runs and agents').Current.BoundingRectangle
    $all = [Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle).Current.BoundingRectangle
    $x = [int]($from.Left + $from.Width / 2); $y = [int]($from.Top + $from.Height / 2)
    $tx = [int]($all.Left + $all.Width / 2); $ty = [int]($all.Bottom - 26 - 12)
    [Mouse]::SetCursorPos($x, $y) | Out-Null
    Start-Sleep -Milliseconds 300
    [Mouse]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    foreach ($i in 1..12) {
        [Mouse]::SetCursorPos([int]($x + ($tx - $x) * $i / 12), [int]($y + ($ty - $y) * $i / 12)) | Out-Null
        # SetCursorPos alone does not always send a move to the window under it.
        [Mouse]::mouse_event(1, 0, 0, 0, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 60
    }
    Start-Sleep -Milliseconds 300
    [Mouse]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep 1
    $panes = (Get-Content -Raw $settings | ConvertFrom-Json).panes
    if (@($panes.column)[-1].what.pane -ne 'commands') { throw "the panel did not move from $x,$y to $tx,$ty in ${all}: $($panes | ConvertTo-Json -Depth 8 -Compress)" }

    # Documents open as a preview, and the choice of view is kept.
    Click-Button 'Files'
    Click-Button 'README.md'
    Click-Button 'Code and preview'
    $view = (Get-Content -Raw $settings | ConvertFrom-Json).view
    if ($view -ne 'split') { throw "the preview did not change to a split view: $view" }
    # The zoom buttons are there only once the picture has been read.
    Click-Button 'dot.png'
    Click-Button 'Zoom in'
    Find-Button '150%' | Out-Null

    Click-Button 'History'
    # ran.txt is new, so there is one file to commit.
    Click-Button 'Commit 1'
    Find-Button 'Commit' | Out-Null
    Find-Button 'Cancel' | Out-Null
    Write-Host '::notice title=Click test::IntelliJ settings, Run, moving a panel, previews, and the commit panel worked with a real mouse'
} finally {
    Stop-Process $p -Force -ErrorAction SilentlyContinue
    Remove-Item (Join-Path $env:APPDATA 'JetBrains\IntelliJIdea2026.1') -Recurse -Force -ErrorAction SilentlyContinue
}
