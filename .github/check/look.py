import os, subprocess
os.makedirs("out", exist_ok=True)
ps = r'''
$ErrorActionPreference = 'Continue'
$env:BEANLENS_NO_LAUNCH = '1'
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/64f5e1f073a88a35e789b2710ba9b8420118376b/install.ps1 | iex
$d = Join-Path $env:LOCALAPPDATA 'Programs\beanlens'
Get-ChildItem $d | Select-Object Name, Length | Format-Table | Out-String
"streams:"; Get-ChildItem $d | ForEach-Object { Get-Item $_.FullName -Stream * } | Where-Object Stream -ne ':$DATA' | Select-Object FileName, Stream | Out-String
"end streams"
Start-Process explorer.exe (Join-Path $d "beanlens-app.exe"); Start-Sleep 10; "opened from Explorer:"; Get-Process beanlens-app,smartscreen -ErrorAction SilentlyContinue | Select-Object Name, MainWindowTitle | Out-String
Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); $i.Save((Join-Path $pwd "out\installed.png"))
$env:BEANLENS_VERSION="v0.1.0"; Get-Process beanlens-app | Stop-Process; Start-Sleep 2; irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/64f5e1f073a88a35e789b2710ba9b8420118376b/install.ps1 | iex
'''
open("x.ps1", "w").write(ps)
r = subprocess.run("powershell -NoProfile -ExecutionPolicy Bypass -File x.ps1", shell=True, capture_output=True)
open("out/log.txt", "wb").write(r.stdout + r.stderr)
