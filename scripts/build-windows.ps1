<#
.SYNOPSIS
    Builds LuminaDOE as a native Windows desktop application (.exe / .msi) via Tauri v2.

.DESCRIPTION
    Checks Windows prerequisites (Rust MSVC toolchain, Visual Studio C++ Build Tools,
    Microsoft Edge WebView2 Runtime, and Tauri CLI v2), runs pure-Rust statistical engine
    tests (`cargo test --workspace`), generates Windows `.ico`/`.png` icons from
    `src-tauri/icons/icon.svg` when needed, and builds NSIS `.exe` and WiX `.msi`
    installers (or a standalone portable `.exe`).

.PARAMETER Target
    Bundle target to build: `all` (NSIS .exe + WiX .msi, default), `nsis`, `msi`, or `portable`.

.PARAMETER SkipTests
    Skip running `cargo test --workspace` before packaging.

.PARAMETER RegenerateIcons
    Force regeneration of `src-tauri/icons/` (.ico and .png files) from `icon.svg`.

.PARAMETER DebugBuild
    Build a debug binary/bundle instead of an optimized release build.

.EXAMPLE
    .\scripts\build-windows.ps1
    .\scripts\build-windows.ps1 -Target nsis
    .\scripts\build-windows.ps1 -Target portable -SkipTests
#>
[CmdletBinding()]
param(
    [ValidateSet("all", "nsis", "msi", "portable")]
    [string]$Target = "all",

    [switch]$SkipTests,

    [switch]$RegenerateIcons,

    [switch]$DebugBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$TauriDir = Join-Path $RepoRoot "src-tauri"
$UiIndex = Join-Path $RepoRoot "ui\index.html"
$IconSvg = Join-Path $TauriDir "icons\icon.svg"
$IconIco = Join-Path $TauriDir "icons\icon.ico"

function Write-Step {
    param([string]$Step, [string]$Message)
    Write-Host ""
    Write-Host "[$Step] $Message" -ForegroundColor Cyan
    Write-Host ("-" * 68) -ForegroundColor DarkGray
}

function Write-Ok {
    param([string]$Message)
    Write-Host "  [OK]   $Message" -ForegroundColor Green
}

function Write-Warn {
    param([string]$Message)
    Write-Host "  [WARN] $Message" -ForegroundColor Yellow
}

function Write-Fail {
    param([string]$Message)
    Write-Host "  [FAIL] $Message" -ForegroundColor Red
}

function Test-WebView2Installed {
    $wv2Guid = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    $regPaths = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$wv2Guid",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$wv2Guid",
        "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$wv2Guid"
    )
    foreach ($regPath in $regPaths) {
        if (Test-Path $regPath) {
            $pv = (Get-ItemProperty -Path $regPath -Name "pv" -ErrorAction SilentlyContinue).pv
            if ($pv -and $pv -ne "0.0.0.0") {
                return $pv
            }
        }
    }
    return $null
}

function Test-MsvcBuildTools {
    if (Get-Command cl.exe -ErrorAction SilentlyContinue) {
        return $true
    }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) {
        $found = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
        if ($found) {
            return $true
        }
    }
    return $false
}

Write-Host ""
Write-Host "====================================================================" -ForegroundColor Blue
Write-Host "  LuminaDOE — Native Windows Tauri v2 Release Builder" -ForegroundColor White
Write-Host "  Repo Root : $RepoRoot" -ForegroundColor Gray
Write-Host "  Target    : $Target ($(if ($DebugBuild) { 'debug' } else { 'release' }))" -ForegroundColor Gray
Write-Host "====================================================================" -ForegroundColor Blue

# -----------------------------------------------------------------------------
# [1/5] Environment & Prerequisite Checks
# -----------------------------------------------------------------------------
Write-Step "1/5" "Checking Windows build prerequisites"

$isWin = [System.Environment]::OSVersion.Platform -eq [System.PlatformID]::Win32NT
if (-not $isWin) {
    Write-Fail "This script must be executed on Windows 10/11 (PowerShell)."
    exit 1
}
Write-Ok "Operating System: Windows ($([System.Environment]::OSVersion.VersionString))"

if (-not (Get-Command rustc -ErrorAction SilentlyContinue) -or -not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Fail "Rust toolchain (rustc / cargo) not found in PATH."
    Write-Host "         Install via: winget install Rustlang.Rustup" -ForegroundColor Yellow
    Write-Host "         Or download: https://rustup.rs" -ForegroundColor Yellow
    exit 1
}
$rustcVer = (& rustc --version).Trim()
$cargoVer = (& cargo --version).Trim()
Write-Ok "Rust: $rustcVer | $cargoVer"

if (Test-MsvcBuildTools) {
    Write-Ok "Visual Studio C++ Build Tools (MSVC linker) detected."
} else {
    Write-Warn "MSVC C++ Build Tools were not auto-detected via cl.exe or vswhere."
    Write-Host "         If linking fails, install 'Desktop development with C++' via:" -ForegroundColor Yellow
    Write-Host "         winget install Microsoft.VisualStudio.2022.BuildTools" -ForegroundColor Yellow
}

$wv2Version = Test-WebView2Installed
if ($wv2Version) {
    Write-Ok "Microsoft Edge WebView2 Runtime detected (v$wv2Version)."
} else {
    Write-Warn "Microsoft Edge WebView2 Runtime not found in registry."
    Write-Host "         Building will still succeed; installers include the silent WebView2 bootstrapper." -ForegroundColor Yellow
    Write-Host "         To run locally: https://developer.microsoft.com/microsoft-edge/webview2/" -ForegroundColor Yellow
}

if (-not (Test-Path $UiIndex)) {
    Write-Fail "Frontend entry file missing: $UiIndex"
    exit 1
}
Write-Ok "Zero-bundler frontend verified: ui/index.html"

$tauriCliOk = $false
try {
    $tauriVerOut = (& cargo tauri --version 2>$null | Out-String).Trim()
    if ($LASTEXITCODE -eq 0 -and $tauriVerOut -match "tauri-cli\s+2\.") {
        $tauriCliOk = $true
        Write-Ok "Tauri CLI detected: $tauriVerOut"
    } elseif ($LASTEXITCODE -eq 0 -and $tauriVerOut) {
        Write-Warn "Detected '$tauriVerOut', expected Tauri CLI v2.x."
    }
} catch {
    $tauriCliOk = $false
}

if (-not $tauriCliOk) {
    Write-Warn "Tauri CLI v2 not found. Installing via Cargo..."
    if (Get-Command cargo-binstall -ErrorAction SilentlyContinue) {
        & cargo binstall -y tauri-cli --version "^2"
    } else {
        & cargo install tauri-cli --version "^2" --locked
    }
    if ($LASTEXITCODE -ne 0) {
        Write-Fail "Failed to install tauri-cli v2."
        exit $LASTEXITCODE
    }
    $tauriVerOut = (& cargo tauri --version).Trim()
    Write-Ok "Installed $tauriVerOut"
}

# -----------------------------------------------------------------------------
# [2/5] Verify Pure-Rust Statistical & Bridge Workspace
# -----------------------------------------------------------------------------
if ($SkipTests) {
    Write-Step "2/5" "Skipping workspace tests (-SkipTests)"
    Write-Warn "Skipped `cargo test --workspace`."
} else {
    Write-Step "2/5" "Running pure-Rust DOE/ANOVA & bridge test suite"
    Push-Location $RepoRoot
    try {
        & cargo test --workspace
        if ($LASTEXITCODE -ne 0) {
            Write-Fail "cargo test --workspace failed."
            exit $LASTEXITCODE
        }
        Write-Ok "All workspace unit and benchmark tests passed."
    } finally {
        Pop-Location
    }
}

# -----------------------------------------------------------------------------
# [3/5] Generate Windows .ico & RGBA .png Icons from icon.svg
# -----------------------------------------------------------------------------
Write-Step "3/5" "Checking application icons (src-tauri/icons)"

$requiredIcons = @(
    (Join-Path $TauriDir "icons\icon.ico"),
    (Join-Path $TauriDir "icons\32x32.png"),
    (Join-Path $TauriDir "icons\128x128.png"),
    (Join-Path $TauriDir "icons\128x128@2x.png"),
    (Join-Path $TauriDir "icons\icon.png")
)

$needIcons = $RegenerateIcons.IsPresent
if (-not $needIcons) {
    foreach ($path in $requiredIcons) {
        if (-not (Test-Path $path)) {
            $needIcons = $true
            break
        }
    }
}
if (-not $needIcons -and (Test-Path $IconSvg) -and (Test-Path $IconIco)) {
    if ((Get-Item $IconSvg).LastWriteTimeUtc -gt (Get-Item $IconIco).LastWriteTimeUtc) {
        $needIcons = $true
    }
}

if ($needIcons) {
    if (-not (Test-Path $IconSvg)) {
        Write-Fail "Source SVG icon missing: $IconSvg"
        exit 1
    }
    Write-Host "  Generating .ico and multi-resolution .png icons from icons/icon.svg..." -ForegroundColor Gray
    Push-Location $TauriDir
    try {
        & cargo tauri icon "icons\icon.svg"
        if ($LASTEXITCODE -ne 0) {
            Write-Fail "Icon generation failed."
            exit $LASTEXITCODE
        }
        Write-Ok "Generated fresh Windows icons from icon.svg."
    } finally {
        Pop-Location
    }
} else {
    Write-Ok "All required icons are present and up to date (use -RegenerateIcons to force)."
}

# -----------------------------------------------------------------------------
# [4/5] Build Native Windows Executable & Installers
# -----------------------------------------------------------------------------
Write-Step "4/5" "Building LuminaDOE native Windows application ($Target)"

$tauriArgs = @("tauri", "build")
if ($DebugBuild) {
    $tauriArgs += "--debug"
}

switch ($Target) {
    "all"      { $tauriArgs += @("--bundles", "nsis,msi") }
    "nsis"     { $tauriArgs += @("--bundles", "nsis") }
    "msi"      { $tauriArgs += @("--bundles", "msi") }
    "portable" { $tauriArgs += "--no-bundle" }
}

Write-Host "  Running: cargo $($tauriArgs -join ' ')" -ForegroundColor Gray
Push-Location $TauriDir
try {
    & cargo @tauriArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Fail "Tauri build failed with exit code $LASTEXITCODE."
        exit $LASTEXITCODE
    }
    Write-Ok "Native Tauri v2 build completed successfully."
} finally {
    Pop-Location
}

# -----------------------------------------------------------------------------
# [5/5] Artifact Summary & SHA-256 Checksums
# -----------------------------------------------------------------------------
Write-Step "5/5" "Build artifacts & SHA-256 verification"

$profileDir = if ($DebugBuild) { "debug" } else { "release" }
$targetDir = Join-Path $TauriDir "target\$profileDir"
$artifacts = @()

$portableExe = Join-Path $targetDir "luminadoe.exe"
if (Test-Path $portableExe) {
    $artifacts += Get-Item $portableExe
}

$nsisDir = Join-Path $targetDir "bundle\nsis"
if (Test-Path $nsisDir) {
    $artifacts += Get-ChildItem -Path $nsisDir -Filter "*.exe" -File
}

$msiDir = Join-Path $targetDir "bundle\msi"
if (Test-Path $msiDir) {
    $artifacts += Get-ChildItem -Path $msiDir -Filter "*.msi" -File
}

if ($artifacts.Count -eq 0) {
    Write-Warn "No output artifacts found under $targetDir."
} else {
    foreach ($file in $artifacts) {
        $sizeMb = [math]::Round($file.Length / 1MB, 2)
        $hash = (Get-FileHash -Path $file.FullName -Algorithm SHA256).Hash
        Write-Host ("  • {0} ({1:N2} MB)" -f $file.Name, $sizeMb) -ForegroundColor White
        Write-Host ("    Path   : {0}" -f $file.FullName) -ForegroundColor Gray
        Write-Host ("    SHA256 : {0}" -f $hash) -ForegroundColor DarkGray
    }
}

$Stopwatch.Stop()
Write-Host ""
Write-Host ("====================================================================") -ForegroundColor Green
Write-Host ("  LuminaDOE Windows build finished in {0:mm\:ss}" -f $Stopwatch.Elapsed) -ForegroundColor Green
Write-Host ("====================================================================") -ForegroundColor Green
Write-Host ""
