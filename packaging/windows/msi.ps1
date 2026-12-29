# Builds the Windows installer: msi.ps1 -Files <folder with the programs> -Version 1.2.3 -Out <file.msi>
param([Parameter(Mandatory)][string]$Files, [Parameter(Mandatory)][string]$Version, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$wix = Join-Path ([IO.Path]::GetTempPath()) 'wix5'
# 5.0.2 is the last version without a maintenance fee agreement.
if (-not (Test-Path "$wix\wix.exe")) {
    dotnet tool install wix --version 5.0.2 --tool-path $wix | Write-Host
    if ($LASTEXITCODE) { throw 'could not install WiX' }
    & "$wix\wix.exe" extension add -g WixToolset.UI.wixext/5.0.2 | Write-Host
    if ($LASTEXITCODE) { throw 'could not add the WiX dialogs' }
}
$said = & "$wix\wix.exe" build "$PSScriptRoot\beanlens.wxs" -arch x64 -ext WixToolset.UI.wixext -pdbtype none `
    -d "Version=$Version" -d "Files=$((Resolve-Path $Files).Path)" -d "Icon=$((Resolve-Path "$PSScriptRoot\..\icon\beanlens.ico").Path)" -o $Out
$said | Write-Host
if ($LASTEXITCODE) {
    Write-Host "::error title=MSI::$(($said | Select-Object -First 15) -join '%0A')"
    exit 1
}
