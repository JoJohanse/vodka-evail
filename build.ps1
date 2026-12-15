<#
.SYNOPSIS
Builds vodka with Evail Speedometer from source, and makes evail.bin from your own game file.

.DESCRIPTION
1. Clones vodka at the tag the patch is made for (github.com/skuza-oss/vodka) into build\, and
   applies vodka\vodka-<tag>-evail.patch.
2. Builds vodka.exe the way vodka's own releases are built (fat LTO, x86-64-v3).
3. Builds the speedometer mod and evail-pack, then packs evail.bin from the game file you name.
   evail.bin holds a few bytes of that file, so make it yourself and don't share it.

Results: out\vodka.exe and out\evail.bin.

Needs: Git, Rust (rustup, stable toolchain, target x86_64-pc-windows-msvc) and the Visual Studio
Build Tools with the C++ workload. About 15 GB of free disk and 10-30 minutes.

.PARAMETER Game
Your game_scarlett_master.exe (build 1.0.2.1).

.PARAMETER VodkaTag
The vodka version to build. Only the tag the patch is named after is known to work.

.EXAMPLE
.\build.ps1 -Game "D:\GTA VI\game_scarlett_master.exe"
#>
param(
    [Parameter(Mandatory = $true)][string]$Game,
    [string]$VodkaTag = 'v0.7.5'
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$work = Join-Path $here 'build'
$out = Join-Path $here 'out'
$patch = Join-Path $here "vodka\vodka-$VodkaTag-evail.patch"

function Step($text) { Write-Host "`n== $text" -ForegroundColor Cyan }
function Run([string]$what, [scriptblock]$cmd) {
    # Git and cargo write their progress to stderr: only the exit code tells a failure.
    $ErrorActionPreference = 'Continue'
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)" }
}

if (-not (Test-Path -LiteralPath $Game -PathType Leaf)) { throw "Game file not found: $Game" }
if (-not (Test-Path -LiteralPath $patch)) { throw "No patch for vodka $VodkaTag in vodka\" }
foreach ($tool in 'git', 'cargo', 'rustup') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is not installed (see README.md)" }
}
Run 'rustup target add' { rustup target add x86_64-pc-windows-msvc }
New-Item -ItemType Directory -Force $work, $out | Out-Null

Step "vodka $VodkaTag with the Evail patch"
$vodka = Join-Path $work "vodka-$VodkaTag"
if (-not (Test-Path (Join-Path $vodka '.git'))) {
    Run 'git clone' { git -c core.autocrlf=false -c advice.detachedHead=false clone --depth 1 --branch $VodkaTag https://github.com/skuza-oss/vodka $vodka }
}
# Already applied (a second run)? The check fails, with a message, when it is not.
$ErrorActionPreference = 'Continue'
git -C $vodka apply --reverse --check $patch 2>&1 | Out-Null
$applied = $LASTEXITCODE -eq 0
$ErrorActionPreference = 'Stop'
if ($applied) {
    'patch already applied'
} else {
    Run 'git apply' { git -C $vodka apply --whitespace=nowarn $patch }
    'patch applied'
}

Step 'Building vodka.exe (takes a while)'
$env:CARGO_TARGET_DIR = Join-Path $work 'vodka-target'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3'
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
Push-Location $vodka
try { Run 'cargo build (vodka)' { cargo build --release --locked -p larp --target x86_64-pc-windows-msvc } } finally { Pop-Location }
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc\release\vodka.exe') (Join-Path $out 'vodka.exe') -Force
Remove-Item env:CARGO_TARGET_DIR, env:RUSTFLAGS, env:CARGO_PROFILE_RELEASE_LTO, env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS

Step 'Building the speedometer mod and evail-pack'
$mod = Join-Path $here 'evail\mods\examples\speedometer'
Push-Location $mod
try { Run 'cargo build (speedometer)' { cargo build --release } } finally { Pop-Location }
# evail-pack carries the mod it links: the speedometer and its settings.
$env:ZROX_DEFAULT_MOD = Join-Path $mod 'target\x86_64-pc-windows-msvc\release\zrox_speedometer.dll'
$env:ZROX_DEFAULT_CONFIG = Join-Path $mod 'zrox.toml'
Push-Location (Join-Path $here 'evail\crates\evail-pack')
try { Run 'cargo build (evail-pack)' { cargo build --release } } finally { Pop-Location }
Remove-Item env:ZROX_DEFAULT_MOD, env:ZROX_DEFAULT_CONFIG

Step 'Packing evail.bin from your game file'
$pack = Join-Path $here 'evail\crates\evail-pack\target\release\evail-pack.exe'
Run 'evail-pack' { & $pack $Game (Join-Path $out 'evail.bin') }

Step 'Done'
"out\vodka.exe and out\evail.bin are ready. Copy both into the folder of your vodka $VodkaTag install,"
"next to its vodka.exe (keep a copy of the original vodka.exe). Then start vodka as usual: the speedometer shows in a vehicle, and F4 opens its menu."
