# One command setup for Windows:
#   powershell -ExecutionPolicy Bypass -File scripts\install.ps1
#
# Installs Rust if it is missing, builds the server, copies the binary next to
# your profile, then checks Chrome and installs ffmpeg if winget can.
$ErrorActionPreference = 'Stop'

$Repo = 'https://github.com/akshatsinghkaushik/bigcommerce-manager'
$Dir = Join-Path $env:LOCALAPPDATA 'bigcommerce-manager\src'
$BinDir = Join-Path $env:LOCALAPPDATA 'bigcommerce-manager\bin'

function Say($message) { Write-Host "`n== $message" -ForegroundColor Cyan }

function Assert-Exit($what) {
  if ($LASTEXITCODE -ne 0) { throw "$what failed with exit code $LASTEXITCODE" }
}

Say '1/4 Rust toolchain'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
  if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw 'Install Rust from https://rustup.rs and run this script again.'
  }
  winget install --id Rustlang.Rustup -e --accept-package-agreements --accept-source-agreements
  Assert-Exit 'winget install Rust'
  $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}
cargo --version
Assert-Exit 'cargo --version'

Say '2/4 source'
if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
  throw 'Install Git from https://git-scm.com/download/win and run this script again.'
}
if (Test-Path (Join-Path $Dir '.git')) {
  git -C $Dir pull -q --ff-only
  Assert-Exit 'git pull'
} else {
  New-Item -ItemType Directory -Force -Path (Split-Path $Dir) | Out-Null
  git clone -q $Repo $Dir
  Assert-Exit 'git clone'
}

Say '3/4 build'
cargo build --release --manifest-path (Join-Path $Dir 'Cargo.toml') --target-dir (Join-Path $Dir 'target')
Assert-Exit 'cargo build'
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
$exe = Join-Path $BinDir 'bigcommerce-manager.exe'
Copy-Item (Join-Path $Dir 'target\release\bigcommerce-manager.exe') $exe -Force
Write-Host "installed $exe"

Say '4/4 checks'
& $exe setup
if ($LASTEXITCODE -ne 0) { Write-Host 'setup reported missing tools; install Chrome and run bigcommerce-manager setup again.' -ForegroundColor Yellow }

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($path -notlike "*$BinDir*") {
  [Environment]::SetEnvironmentVariable('Path', "$BinDir;$path", 'User')
  Write-Host "`nAdded $BinDir to your user PATH. Open a new terminal to use it."
}

Write-Host @"

Two steps left:

  bigcommerce-manager config --store https://store-abc.mybigcommerce.com
  bigcommerce-manager login open      # sign in once in the window that opens

"@
