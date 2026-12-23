# Local build for DesktopPet 2.0.
#
#   .\build.ps1          checks + release build, output in dist\
#   .\build.ps1 -Fast    skip format and clippy checks
#
# Output: dist\DesktopPet.exe and dist\DesktopPet.exe.sha256

param(
    [switch]$Fast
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

$sizeKb = [math]::Round((Get-Item $exe).Length / 1KB)
Write-Host ""
Write-Host "Built $exe ($sizeKb KB)" -ForegroundColor Green
Write-Host "SHA256 $hash"
