import os, subprocess
os.makedirs("out", exist_ok=True)
ps = r'''
$ErrorActionPreference = 'Continue'
$env:BEANLENS_NO_LAUNCH = '1'
irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/feat/0.3/install.ps1 | iex
$d = Join-Path $env:LOCALAPPDATA 'Programs\beanlens'
Get-ChildItem $d | Select-Object Name, Length | Format-Table | Out-String
"streams:"; Get-ChildItem $d | ForEach-Object { Get-Item $_.FullName -Stream * } | Where-Object Stream -ne ':$DATA' | Select-Object FileName, Stream | Out-String
"end streams"
'''
open("x.ps1", "w").write(ps)
r = subprocess.run("powershell -NoProfile -ExecutionPolicy Bypass -File x.ps1", shell=True, capture_output=True)
open("out/log.txt", "wb").write(r.stdout + r.stderr)
