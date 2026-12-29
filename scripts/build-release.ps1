<#
.SYNOPSIS
    Builds Yafa, puts the program into target/app and an archive to pass on into dist.
#>

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoToml = Get-Content -LiteralPath (Join-Path $repoRoot "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Cargo.toml has no version."
}
& (Join-Path $PSScriptRoot "package-windows.ps1") -Version $Matches[1]

$appDir = Join-Path $repoRoot "target\app"
$app = Join-Path $appDir "yafa.exe"
New-Item -ItemType Directory -Path $appDir -Force | Out-Null

# Windows doesn't let a running program be replaced, but it can be renamed.
$old = Join-Path $appDir "yafa-old-*.exe"
if (Test-Path -LiteralPath $app) {
    Move-Item -LiteralPath $app -Destination $old.Replace("*", (Get-Date -Format "yyyyMMddHHmmss"))
}
Copy-Item -LiteralPath (Join-Path $repoRoot "target\release\yafa.exe") -Destination $app
Remove-Item -Path $old -Force -ErrorAction SilentlyContinue

Write-Host "  Program : $app"
if (Test-Path -Path $old) {
    Write-Host "Yafa is still open. Restart it to use the new version."
}
