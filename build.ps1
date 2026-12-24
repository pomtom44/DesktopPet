# Local build for DesktopPet 2.0.
#
#   .\build.ps1          checks + release build, output in dist\
#   .\build.ps1 -Fast    skip format and clippy checks
#   .\build.ps1 -NoClean keep the cargo build cache (target\), so the next build is fast.
#
# By default the cargo build cache (target\, about 2 GB) is deleted after the build,
# so every build compiles everything again.
#
# Output: dist\DesktopPet.exe and dist\DesktopPet.exe.sha256. Anything else in dist\
# (settings.toml, DesktopPet.log, pets\ and other files left by running the EXE there)
# is removed, so dist\ holds only the two release files.

param(
    [switch]$Fast,
    [switch]$NoClean
)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Invoke-Step {
    param([string]$Name, [scriptblock]$Command)
    Write-Host "==> $Name" -ForegroundColor Cyan
    & $Command
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $Name" -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "cargo not found. Install Rust from https://rustup.rs/ and open a new terminal." -ForegroundColor Red
    exit 1
}

if (-not $Fast) {
    Invoke-Step 'Format check' { cargo fmt --all --check }
    Invoke-Step 'Clippy'       { cargo clippy --all-targets -- -D warnings }
    Invoke-Step 'Tests'        { cargo test }
}

Invoke-Step 'Release build' { cargo build --release }

$dist = Join-Path $PSScriptRoot 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$exe = Join-Path $dist 'DesktopPet.exe'
Copy-Item 'target\release\DesktopPet.exe' $exe -Force

$hash = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()
Set-Content -Path "$exe.sha256" -Value $hash -NoNewline -Encoding ascii

Write-Host "==> Clean up" -ForegroundColor Cyan
# Keep only the release files in dist\.
$keep = @('DesktopPet.exe', 'DesktopPet.exe.sha256')
Get-ChildItem $dist -Force | Where-Object { $keep -notcontains $_.Name } | ForEach-Object {
    $item = $_
    try {
        Remove-Item $item.FullName -Recurse -Force -ErrorAction Stop
        Write-Host "  removed dist\$($item.Name)"
    } catch {
        Write-Host "  could not remove dist\$($item.Name): $($_.Exception.Message)" -ForegroundColor Yellow
    }
}
if (-not $NoClean) {
    cargo clean
    if ($LASTEXITCODE -ne 0) {
        Write-Host "  cargo clean failed; target\ was left in place" -ForegroundColor Yellow
    }
}

$sizeKb = [math]::Round((Get-Item $exe).Length / 1KB)
Write-Host ""
Write-Host "Built $exe ($sizeKb KB)" -ForegroundColor Green
Write-Host "SHA256 $hash"
