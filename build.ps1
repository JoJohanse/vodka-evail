<#
.SYNOPSIS
Builds vodka with Evail's DriveHUD from source, and makes evail.bin from your own game file.

.DESCRIPTION
1. Clones vodka at the tag the patch is made for (github.com/skuza-oss/vodka) into build\, and
   applies vodka\vodka-<tag>-evail.patch.
2. Builds vodka.exe the way vodka's own releases are built (fat LTO, x86-64-v3).
3. Builds the DriveHUD mod and evail-pack, then packs evail.bin from the game file you name.
   evail.bin holds a few bytes of that file, so make it yourself and don't share it.

Results: out\vodka.exe and out\evail.bin.

With -Release it makes the ready-made download instead, and needs no game file:
out\evail-drivehud-<Version>-vodka-<tag>.zip with install.cmd, uninstall.cmd, vodka.exe and evail-pack.exe,
but no evail.bin (install.cmd makes it from each player's own game file).
Run it from a folder outside your user folder (such as C:\vodka-evail): the programs name the
folder they were built in, and the download is refused if that is your user folder.

Needs: Git, Rust (rustup, stable toolchain, target x86_64-pc-windows-msvc) and the Visual Studio
Build Tools with the C++ workload. About 15 GB of free disk and 10-30 minutes.

.PARAMETER Game
Your game_scarlett_master.exe (build 1.0.2.1).

.PARAMETER VodkaTag
The vodka version to build. Only the tag the patch is named after is known to work.

.PARAMETER Release
Make the ready-made download (the zip on the Releases page) instead of evail.bin.

.PARAMETER Version
The DriveHUD version written into the download's name and text.

.EXAMPLE
.\build.ps1 -Game "D:\GTA VI\game_scarlett_master.exe"

.EXAMPLE
.\build.ps1 -Release -Version v1.3.1
#>
param(
    [string]$Game,
    [string]$VodkaTag = 'v0.8.1',
    [switch]$Release,
    [string]$Version = 'v1.3.1'
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$work = Join-Path $here 'build'
$out = Join-Path $here 'out'
$patch = Join-Path $here "vodka\vodka-$VodkaTag-evail.patch"

function Step($text) { Write-Host "`n== $text" -ForegroundColor Cyan }
# SHA256 by .NET (Get-FileHash and Compress-Archive are missing when Windows PowerShell is started
# from PowerShell 7, which hands it its own module path).
function Get-Sha256([string]$file) {
    $sha = [Security.Cryptography.SHA256]::Create(); $s = [IO.File]::OpenRead($file)
    try { -join ($sha.ComputeHash($s) | ForEach-Object { $_.ToString('x2') }) } finally { $s.Dispose(); $sha.Dispose() }
}
# Rust writes source paths into the programs (panic messages): these flags put short names in place
# of your user folder, Cargo's folder and this folder, so a vodka.exe you share does not name your user folder.
# The last match wins, so the most specific comes last.
function Remap-Flags {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
    @("--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$rustupHome=rustup",
      "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$here=vodka-evail")
}
# How often a path is in a program (ASCII or UTF-16).
function Count-Path([string]$file, [string]$path) {
    $bytes = [IO.File]::ReadAllBytes($file)
    $n = 0
    foreach ($t in [Text.Encoding]::ASCII.GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes)) {
        $n += ([regex]::Matches($t, [regex]::Escape($path), 'IgnoreCase')).Count
    }
    $n
}
function Run([string]$what, [scriptblock]$cmd) {
    # Git and cargo write their progress to stderr: only the exit code tells a failure.
    $ErrorActionPreference = 'Continue'
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)" }
}

if (-not $Release) {
    if (-not $Game) { throw 'Name your game file: .\build.ps1 -Game "D:\path\to\game_scarlett_master.exe"' }
    if (-not (Test-Path -LiteralPath $Game -PathType Leaf)) { throw "Game file not found: $Game" }
}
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
# A clone made with core.autocrlf=true (Git for Windows' default) checks the patch out with CRLF line
# ends, which git apply cannot match against vodka's LF files: apply an LF copy of it.
$lfPatch = Join-Path $work "vodka-$VodkaTag-evail.lf.patch"
$latin1 = [Text.Encoding]::GetEncoding(28591)
[IO.File]::WriteAllText($lfPatch, [IO.File]::ReadAllText($patch, $latin1).Replace("`r`n", "`n"), $latin1)
$patch = $lfPatch
# Already applied (a second run)? The check fails, with a message, when it is not.
$ErrorActionPreference = 'Continue'
git -C $vodka apply --reverse --check $patch 2>&1 | Out-Null
$applied = $LASTEXITCODE -eq 0
$ErrorActionPreference = 'Stop'
if ($applied) {
    'patch already applied'
} else {
    # A build folder with an older patch on it (an update): back to the tag first. build\ is this
    # script's own, so nothing of yours is in it.
    Run 'git checkout' { git -C $vodka checkout -q -- . }
    Run 'git clean' { git -C $vodka clean -fdq }
    Run 'git apply' { git -C $vodka apply --whitespace=nowarn $patch }
    'patch applied'
}

Step 'Building vodka.exe (takes a while)'
$env:CARGO_TARGET_DIR = Join-Path $work 'vodka-target'
# As vodka's own release build (x86-64-v3, fat LTO, one codegen unit), with the paths taken out and
# only the .pdb's file name (not its folder) written into vodka.exe.
Remove-Item env:RUSTFLAGS -ErrorAction SilentlyContinue
$env:CARGO_ENCODED_RUSTFLAGS = (@('-Ctarget-cpu=x86-64-v3', '-Clink-arg=/PDBALTPATH:%_PDB%') + (Remap-Flags)) -join [char]0x1f
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
Push-Location $vodka
try { Run 'cargo build (vodka)' { cargo build --release --locked -p larp --target x86_64-pc-windows-msvc } } finally { Pop-Location }
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc\release\vodka.exe') (Join-Path $out 'vodka.exe') -Force
Remove-Item env:CARGO_TARGET_DIR, env:CARGO_ENCODED_RUSTFLAGS, env:CARGO_PROFILE_RELEASE_LTO, env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS

Step 'Building the DriveHUD mod and evail-pack'
$mod = Join-Path $here 'evail\mods\examples\speedometer'
# The mod's own link flags are in its .cargo\config.toml; --config adds the path flags to them.
$modFlags = 'target.x86_64-pc-windows-msvc.rustflags=[' + ((Remap-Flags | ForEach-Object { "'$_'" }) -join ', ') + ']'
Push-Location $mod
try { Run 'cargo build (speedometer)' { cargo build --release --config $modFlags } } finally { Pop-Location }
# evail-pack carries the mod it links: DriveHUD and its settings.
$env:ZROX_DEFAULT_MOD = Join-Path $mod 'target\x86_64-pc-windows-msvc\release\zrox_speedometer.dll'
$env:ZROX_DEFAULT_CONFIG = Join-Path $mod 'zrox.toml'
$env:CARGO_ENCODED_RUSTFLAGS = (Remap-Flags) -join [char]0x1f
Push-Location (Join-Path $here 'evail\crates\evail-pack')
try { Run 'cargo build (evail-pack)' { cargo build --release } } finally { Pop-Location }
Remove-Item env:ZROX_DEFAULT_MOD, env:ZROX_DEFAULT_CONFIG, env:CARGO_ENCODED_RUSTFLAGS

$pack = Join-Path $here 'evail\crates\evail-pack\target\release\evail-pack.exe'
if ($Release) {
    Step 'Making the download (no evail.bin in it: each player makes their own)'
    # Your user folder (and so your Windows name) must not be in a program you share. This folder can
    # be: vodka finds its source folder through it (CARGO_MANIFEST_DIR) and the C code of its audio
    # decoder names its files, so make downloads from a plain folder such as C:\vodka-evail.
    foreach ($f in (Join-Path $out 'vodka.exe'), $pack) {
        $mine = Count-Path $f $env:USERPROFILE
        if ($mine) { throw "$(Split-Path -Leaf $f) holds your user folder $mine times: build from a folder outside it (such as C:\vodka-evail)" }
        "$(Split-Path -Leaf $f): your user folder 0 times, this folder $(Count-Path $f $here) times"
    }
    $name = "evail-drivehud-$Version-vodka-$VodkaTag"
    $dir = Join-Path $out $name
    if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
    New-Item -ItemType Directory $dir | Out-Null
    # install.cmd and uninstall.cmd on top, what they use in files\.
    $files = Join-Path $dir 'files'
    New-Item -ItemType Directory $files | Out-Null
    Copy-Item (Join-Path $out 'vodka.exe') $files
    Copy-Item $pack $files
    Copy-Item (Join-Path $here 'LICENSE') (Join-Path $dir 'LICENSE.txt')
    $inst = Join-Path $here 'install'
    foreach ($f in @(('install.cmd', $dir), ('uninstall.cmd', $dir), ('make-evail-bin.cmd', $files), ('setup.ps1', $files))) {
        $t = [IO.File]::ReadAllText((Join-Path $inst $f[0])).Replace("`r`n", "`n").Replace("`n", "`r`n").Replace('@VODKA@', $VodkaTag.TrimStart('v'))
        # ASCII: Windows' own PowerShell reads a file without a byte order mark in the PC's code page.
        if ($t -match '[^\x00-\x7F]') { throw "$($f[0]) has characters outside ASCII" }
        [IO.File]::WriteAllText((Join-Path $f[1] $f[0]), $t)
    }
    $txt = @"
Evail's DriveHUD $Version for vodka $VodkaTag (formerly Evail Speedometer)
A speedometer in four styles, your GPS route, a key panel and a small settings menu (F3).

INSTALL
1. Install vodka $VodkaTag (https://github.com/skuza-oss/vodka/releases) and check that the game runs.
2. Unzip this download to a folder, and double-click install.cmd.
   It finds your vodka folder and your own game_scarlett_master.exe (build 1.0.2.1), or asks for them.
   It makes evail.bin from your game file, keeps vodka's own vodka.exe as vodka.exe.original,
   and puts DriveHUD in place.
3. Start vodka as usual and get in a vehicle: the speedometer shows. F3 opens its menu
   (on a controller: hold the right stick in FIRST, then press d-pad down). Style, Position and Size
   in the menu change how it looks, move it and make it bigger or smaller.
   Another key for the menu: go to its Menu key row, press Enter and then the key you want.
   Updating from v1.3.0? Your menu key stays as it was (F4), until you change it there.

REMOVE
Double-click uninstall.cmd: it puts vodka's own vodka.exe back and deletes evail.bin.
To start once without DriveHUD, set LARP_EVAIL=0.

BY HAND
1. Drag your own game_scarlett_master.exe, or its folder, onto files\make-evail-bin.cmd: it writes files\evail.bin.
2. In your vodka folder (where its vodka.exe is), rename vodka.exe to vodka.exe.original.
3. Copy files\vodka.exe and files\evail.bin into your vodka folder.

ABOUT THESE FILES
install.cmd, uninstall.cmd  start files\setup.ps1, plain text you can read. It needs no administrator
                            rights and changes only your vodka folder.
files\vodka.exe             vodka $VodkaTag built from source with the patch in the repository below.
files\evail-pack.exe        makes evail.bin: it reads your game file on your PC. No game files are in this download.
evail.bin holds a few bytes of your own game file: don't share it.
SHA256SUMS.txt              checksums of the files.
Source, build script and licence (GPL-3.0-or-later): https://github.com/evaildev/vodka-evail
Not affiliated with Rockstar Games or Take-Two Interactive.
"@
    [IO.File]::WriteAllText((Join-Path $dir 'INSTALL.txt'), ($txt.Replace("`r`n", "`n").Replace("`n", "`r`n")))
    $sums = Get-ChildItem $dir -File -Recurse | Sort-Object FullName | ForEach-Object { '{0}  {1}' -f (Get-Sha256 $_.FullName), $_.FullName.Substring($dir.Length + 1) }
    [IO.File]::WriteAllText((Join-Path $dir 'SHA256SUMS.txt'), (($sums -join "`r`n") + "`r`n"))
    $zip = "$dir.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($dir, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
    Step 'Done'
    "$zip is ready, with SHA256 $(Get-Sha256 $zip)."
    return
}

Step 'Packing evail.bin from your game file'
Run 'evail-pack' { & $pack $Game (Join-Path $out 'evail.bin') }

Step 'Done'
"out\vodka.exe and out\evail.bin are ready. Copy both into the folder of your vodka $VodkaTag install,"
"next to its vodka.exe (keep a copy of the original vodka.exe). Then start vodka as usual: the speedometer shows in a vehicle, and F3 (or right stick held in, then d-pad down) opens its menu."
