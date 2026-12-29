# Installs or updates beanlens for the current Windows user. No administrator rights needed.
#
#   irm https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.ps1 | iex
#
# It downloads the release zip from GitHub, checks it against the published SHA-256 list,
# unpacks it into %LOCALAPPDATA%\Programs\beanlens and adds a Start menu shortcut.
# Remove it again from Windows Settings > Apps.
#
# Options (environment variables):
#   BEANLENS_VERSION    install this version, e.g. v0.3.0
#   BEANLENS_ZIP        install this zip instead of downloading one
#   BEANLENS_NO_LAUNCH  do not open the app when done
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $repo = 'YuuuuuuYu/beanlens'
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\beanlens'
    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'beanlens.lnk'
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\beanlens'

    if (-not [Environment]::Is64BitOperatingSystem) { throw 'beanlens needs 64-bit Windows.' }
    if (Get-Process beanlens-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" }) {
        throw 'beanlens is running. Close it and run this again.'
    }
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('beanlens-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        if ($env:BEANLENS_ZIP) {
            $zip = (Resolve-Path $env:BEANLENS_ZIP).Path
        } else {
            $releases = Invoke-RestMethod "https://api.github.com/repos/$repo/releases?per_page=20"
            $release = $releases | Where-Object {
                (-not $env:BEANLENS_VERSION -or $_.tag_name -eq $env:BEANLENS_VERSION) -and
                ($_.assets.name -like '*-windows-x64.zip') -and ($_.assets.name -contains 'SHA256SUMS')
            } | Select-Object -First 1
            if (-not $release) { throw 'No matching release was found.' }
            $asset = $release.assets | Where-Object { $_.name -like '*-windows-x64.zip' } | Select-Object -First 1
            $sums = $release.assets | Where-Object { $_.name -eq 'SHA256SUMS' }
            Write-Host "Downloading $($asset.name)"
            $zip = Join-Path $tmp $asset.name
            Invoke-WebRequest -UseBasicParsing $asset.browser_download_url -OutFile $zip
            Invoke-WebRequest -UseBasicParsing $sums.browser_download_url -OutFile (Join-Path $tmp 'SHA256SUMS')
            $want = Get-Content (Join-Path $tmp 'SHA256SUMS') | ForEach-Object {
                $hash, $name = $_ -split '\s+\*?', 2
                if ($name -eq $asset.name) { $hash }
            }
            # Get-FileHash and Expand-Archive break when Windows PowerShell is started from PowerShell 7.
            $stream = [IO.File]::OpenRead($zip)
            try { $bytes = [Security.Cryptography.SHA256]::Create().ComputeHash($stream) } finally { $stream.Dispose() }
            $have = -join ($bytes | ForEach-Object { $_.ToString('x2') })
            if (-not $want -or $have -ne $want) {
                throw 'The download does not match its published checksum. Nothing was installed.'
            }
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, (Join-Path $tmp 'files'))
        $exe = Get-ChildItem (Join-Path $tmp 'files') -Recurse -Filter 'beanlens-app.exe' | Select-Object -First 1
        if (-not $exe) { throw 'beanlens-app.exe is missing from the archive.' }
        # Installed with the .msi before: take it out first, so that the app list has one entry.
        Get-ChildItem (Split-Path $key) -ErrorAction SilentlyContinue | Get-ItemProperty |
            Where-Object { $_.DisplayName -eq 'beanlens' -and $_.WindowsInstaller } | ForEach-Object {
                $p = Start-Process msiexec.exe -ArgumentList "/x $($_.PSChildName) /qn /norestart" -Wait -PassThru
                if ($p.ExitCode) { throw "could not replace the installed version (msiexec: $($p.ExitCode))" }
            }
        if (Test-Path $dir) {
            # Never clear a folder that this script did not make.
            if (-not (Test-Path (Join-Path $dir 'beanlens-app.exe'))) { throw "$dir exists and is not a beanlens folder." }
            Remove-Item $dir -Recurse -Force
        }
        New-Item -ItemType Directory (Split-Path $dir) -Force | Out-Null
        Copy-Item $exe.Directory.FullName $dir -Recurse
    } finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $app = Join-Path $dir 'beanlens-app.exe'
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
    $link.TargetPath = $app
    $link.WorkingDirectory = [Environment]::GetFolderPath('UserProfile')
    $link.Description = 'Review Spring code by API, service, repository and table'
    $link.Save()

    $remove = Join-Path $dir 'uninstall.ps1'
    @(
        "Get-Process beanlens-app -ErrorAction SilentlyContinue | Where-Object { `$_.Path -like '$($dir.Replace("'", "''"))\*' } | Stop-Process"
        "Remove-Item '$($menu.Replace("'", "''"))' -Force -ErrorAction SilentlyContinue"
        "Remove-Item '$key' -Recurse -Force -ErrorAction SilentlyContinue"
        "Start-Sleep 1"
        "Remove-Item '$($dir.Replace("'", "''"))' -Recurse -Force"
    ) | Set-Content $remove -Encoding UTF8
    $version = (Get-Item $app).VersionInfo.ProductVersion
    New-Item $key -Force | Out-Null
    $values = @{
        DisplayName = 'beanlens'; DisplayVersion = "$version"; DisplayIcon = $app; Publisher = 'beanlens contributors'
        InstallLocation = $dir; URLInfoAbout = "https://github.com/$repo"
        UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$remove`""
    }
    foreach ($v in $values.GetEnumerator()) { Set-ItemProperty $key $v.Key $v.Value }
    foreach ($v in 'NoModify', 'NoRepair') { Set-ItemProperty $key $v 1 -Type DWord }

    Write-Host "beanlens $version is installed. Find it in the Start menu."
    if (-not $env:BEANLENS_NO_LAUNCH) { Start-Process $app -WorkingDirectory ([Environment]::GetFolderPath('UserProfile')) }
}
