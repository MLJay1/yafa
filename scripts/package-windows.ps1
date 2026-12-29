<#
.SYNOPSIS
    Builds and packages Yafa for Windows (x86_64) as a ZIP archive and as a single yafa.exe, each with a SHA-256 checksum.

.PARAMETER Version
    Version in the name of the archive (default: the one in Cargo.toml).

.PARAMETER OutDir
    Output directory for the generated .zip, .exe and .sha256 files (default: dist).

.PARAMETER SkipBuild
    Skip running `cargo build --release -p yafa-gui` and package the existing release binary.
#>

[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$OutDir = "dist",
    [switch]$SkipBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Find-VcVars64 {
    $vswhereCandidates = @()
    if (-not [string]::IsNullOrEmpty(${env:ProgramFiles(x86)})) {
        $vswhereCandidates += Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    }
    if (-not [string]::IsNullOrEmpty($env:ProgramFiles)) {
        $vswhereCandidates += Join-Path $env:ProgramFiles "Microsoft Visual Studio\Installer\vswhere.exe"
    }

    foreach ($vswhere in $vswhereCandidates) {
        if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
            $installPaths = @(& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null)
            $installPath = if ($installPaths.Count -gt 0) { [string]$installPaths[0] } else { "" }
            if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($installPath)) {
                $candidate = Join-Path ($installPath.Trim()) "VC\Auxiliary\Build\vcvars64.bat"
                if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                    return $candidate
                }
            }
        }
    }

    $fallbackPaths = @(
        "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Professional\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Enterprise\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
    )

    foreach ($path in $fallbackPaths) {
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            return $path
        }
    }

    return $null
}

function Import-MsvcEnvironment {
    $clCmd = Get-Command cl.exe -ErrorAction SilentlyContinue
    $linkCmd = Get-Command link.exe -ErrorAction SilentlyContinue
    $hasMsvcLink = ($null -ne $linkCmd) -and ($linkCmd.Source -notmatch '[\\/]usr[\\/]bin[\\/]link\.exe$')

    if (($null -ne $clCmd) -and $hasMsvcLink) {
        return
    }

    $vcvarsPath = Find-VcVars64
    if ($null -eq $vcvarsPath) {
        throw "MSVC toolchain (cl.exe / link.exe) not found on PATH and VS 2022 Build Tools vcvars64.bat could not be located."
    }

    Write-Host "Initializing MSVC environment from: $vcvarsPath"
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = "cmd.exe"
    $psi.Arguments = "/d /s /c `"call `"$vcvarsPath`" >nul && set`""
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.CreateNoWindow = $true

    $proc = [System.Diagnostics.Process]::Start($psi)
    $stdout = $proc.StandardOutput.ReadToEnd()
    $proc.WaitForExit()

    if ($proc.ExitCode -ne 0) {
        throw "Failed to initialize MSVC environment via '$vcvarsPath' (exit code $($proc.ExitCode))."
    }

    foreach ($line in ($stdout -split "`r?`n")) {
        if ($line -match '^([^=]+)=(.*)$') {
            [System.Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], "Process")
        }
    }
}

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Version) {
    $cargoToml = Get-Content -LiteralPath (Join-Path $repoRoot "Cargo.toml") -Raw
    if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
        throw "Cargo.toml has no version."
    }
    $Version = $Matches[1]
}
if ([System.IO.Path]::IsPathRooted($OutDir)) {
    $outDirFull = $OutDir
} else {
    $outDirFull = Join-Path $repoRoot $OutDir
}

if (-not $SkipBuild) {
    Import-MsvcEnvironment

    Write-Host "Building Yafa (release)..."
    Push-Location -LiteralPath $repoRoot
    try {
        & cargo build --release -p yafa-gui
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release -p yafa-gui failed with exit code $LASTEXITCODE."
        }
    } finally {
        Pop-Location
    }
}

$targetDir = Join-Path $repoRoot "target"
$releaseDir = Join-Path $targetDir "release"
$binaryPath = Join-Path $releaseDir "yafa.exe"

if (-not (Test-Path -LiteralPath $binaryPath -PathType Leaf)) {
    throw "Release binary not found at '$binaryPath'. Run without -SkipBuild to compile it first."
}

$archiveBaseName = "yafa-$Version-windows-x86_64"
$archiveName = "$archiveBaseName.zip"
$archivePath = Join-Path $outDirFull $archiveName

# No version in the name, so that a new version replaces the old file and shortcuts keep working.
$standaloneName = "yafa.exe"
$standalonePath = Join-Path $outDirFull $standaloneName

$stagingRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("yafa-stage-" + [System.Guid]::NewGuid().ToString("N"))
$stageDir = Join-Path $stagingRoot $archiveBaseName

try {
    New-Item -ItemType Directory -Path $stageDir -Force | Out-Null
    New-Item -ItemType Directory -Path $outDirFull -Force | Out-Null

    Copy-Item -LiteralPath $binaryPath -Destination (Join-Path $stageDir "yafa.exe")

    $readmePath = Join-Path $repoRoot "README.md"
    if (Test-Path -LiteralPath $readmePath -PathType Leaf) {
        Copy-Item -LiteralPath $readmePath -Destination (Join-Path $stageDir "README.md")
    }

    $licenseFiles = @(Get-ChildItem -Path $repoRoot -Filter "LICENSE*" -File -ErrorAction SilentlyContinue)
    foreach ($licenseFile in $licenseFiles) {
        Copy-Item -LiteralPath $licenseFile.FullName -Destination (Join-Path $stageDir $licenseFile.Name)
    }
    $fontLicense = Join-Path $repoRoot "crates\yafa-gui\assets\fonts\Inconsolata-OFL.txt"
    Copy-Item -LiteralPath $fontLicense -Destination (Join-Path $stageDir "LICENSE-Inconsolata")

    if (Test-Path -LiteralPath $archivePath -PathType Leaf) {
        Remove-Item -LiteralPath $archivePath -Force
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $stagingRoot,
        $archivePath,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $false
    )

    Copy-Item -LiteralPath $binaryPath -Destination $standalonePath -Force

    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    Write-Host ""
    Write-Host "Packages created successfully:"
    foreach ($name in @($archiveName, $standaloneName)) {
        $path = Join-Path $outDirFull $name
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        [System.IO.File]::WriteAllText("$path.sha256", "$hash  $name`n", $utf8NoBom)
        $sizeMb = "{0:N2}" -f ((Get-Item -LiteralPath $path).Length / 1MB)
        Write-Host "  $path"
        Write-Host "    $sizeMb MB, SHA-256 $hash"
    }
} finally {
    if (Test-Path -LiteralPath $stagingRoot) {
        Remove-Item -LiteralPath $stagingRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
