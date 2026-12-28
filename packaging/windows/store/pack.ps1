# Builds the Microsoft Store package from the zip in dist, then installs a test-signed copy,
# starts it, and removes it again.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$zip = Get-ChildItem dist/beanlens-*-windows-x64.zip | Select-Object -First 1
$version = [regex]::Match($zip.Name, 'v(\d+\.\d+\.\d+)').Groups[1].Value
if (-not $version) { throw "no version in $($zip.Name)" }

$work = Join-Path ([IO.Path]::GetTempPath()) 'beanlens-store'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $work, store -Force | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($zip.FullName, $work)
$root = (Get-ChildItem $work -Directory | Select-Object -First 1).FullName
Copy-Item (Join-Path $here 'Assets') $root -Recurse
$xml = [IO.File]::ReadAllText((Join-Path $here 'AppxManifest.xml'))
$xml = $xml.Replace('@NAME@', $env:STORE_NAME).Replace('@PUBLISHER_NAME@', $env:STORE_PUBLISHER_NAME)
$xml = $xml.Replace('@PUBLISHER@', $env:STORE_PUBLISHER).Replace('@VERSION@', $version)
[IO.File]::WriteAllText((Join-Path $root 'AppxManifest.xml'), $xml)

$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
$bin = $sdk.DirectoryName
# The resource index lets Windows pick the right icon size.
Push-Location $root
& "$bin\makepri.exe" createconfig /cf (Join-Path $work 'pri.xml') /dq ko-KR /o | Out-Null
& "$bin\makepri.exe" new /pr $root /cf (Join-Path $work 'pri.xml') /of (Join-Path $root 'resources.pri') /o | Out-Null
Pop-Location
if ($LASTEXITCODE) { throw 'makepri failed' }
$out = Join-Path (Resolve-Path store) "beanlens-v$version-store.msix"
& "$bin\makeappx.exe" pack /d $root /p $out /o
if ($LASTEXITCODE) { throw 'makeappx failed' }

# The Store signs the real one. A throwaway certificate is enough to see that it installs and starts.
$test = Join-Path $work 'test.msix'
Copy-Item $out $test
$cert = New-SelfSignedCertificate -Type Custom -Subject $env:STORE_PUBLISHER -KeyUsage DigitalSignature `
    -CertStoreLocation 'Cert:\CurrentUser\My' -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
$pub = Join-Path $work 'test.cer'
Export-Certificate $cert -FilePath $pub | Out-Null
Import-Certificate $pub -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople' | Out-Null
try {
    & "$bin\signtool.exe" sign /fd SHA256 /sha1 $cert.Thumbprint $test
    if ($LASTEXITCODE) { throw 'signtool failed' }
    Add-AppxPackage $test
    $app = Get-AppxPackage $env:STORE_NAME
    if (-not $app) { throw 'the package is not installed' }
    Start-Process "shell:AppsFolder\$($app.PackageFamilyName)!beanlens"
    Start-Sleep 12
    $p = Get-Process beanlens-app -ErrorAction SilentlyContinue
    if (-not $p) { throw 'the installed app did not stay open' }
    if ($p.Path -notlike '*WindowsApps*') { throw "started from the wrong place: $($p.Path)" }
    $p | Stop-Process -Force
    Remove-AppxPackage $app.PackageFullName
    Write-Host "::notice title=Store package::$($app.PackageFullName) installed and started"
} catch {
    Write-Host "::error title=Store package::$_"
    throw
} finally {
    Get-ChildItem Cert:\LocalMachine\TrustedPeople, Cert:\CurrentUser\My | Where-Object Thumbprint -eq $cert.Thumbprint | Remove-Item
}
