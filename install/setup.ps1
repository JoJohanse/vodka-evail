# Installs or removes Evail's DriveHUD. Started by install.cmd and uninstall.cmd; works with the
# PowerShell that comes with Windows. It changes nothing outside your vodka folder and needs no
# administrator rights.
#
#   install:   asks for your vodka folder and your own game file (it looks for both first), makes
#              evail.bin from the game file, keeps vodka's own vodka.exe as vodka.exe.original, and
#              puts DriveHUD's vodka.exe and evail.bin in place. Run it again to update.
#   uninstall: puts vodka.exe.original back and deletes evail.bin.
#
# Paths can be given too (or dropped on install.cmd): the vodka folder, and the game file or its
# folder, in any order. -Yes answers the questions with what was found.
param(
    [Parameter(Mandatory)][ValidateSet('install', 'uninstall')][string]$Do,
    [switch]$Yes,
    [Parameter(ValueFromRemainingArguments)][string[]]$Paths
)
$ErrorActionPreference = 'Stop'
$VodkaVersion = '@VODKA@'
$GameExe = 'game_scarlett_master.exe'
# Only DriveHUD's vodka.exe has this text in it.
$Mark = 'evail-keys.ini'

# A message for the player, without PowerShell's own red wall of text.
function Stop-Here([string]$text) { throw [InvalidOperationException]::new($text) }
function Say([string]$text, [string]$color = 'Gray') { Write-Host $text -ForegroundColor $color }

function Ask-YesNo([string]$question) {
    if ($Yes) { return $true }
    (Read-Host "$question [y/N]").Trim() -match '^(y|yes)$'
}

# Whether `file` is DriveHUD's vodka.exe (and not vodka's own).
function Test-DriveHud([string]$file) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($file))
    $text.IndexOf($Mark, [StringComparison]::Ordinal) -ge 0
}

function Test-SameFile([string]$a, [string]$b) {
    if ((Get-Item -LiteralPath $a).Length -ne (Get-Item -LiteralPath $b).Length) { return $false }
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $sums = foreach ($f in $a, $b) {
            $s = [IO.File]::OpenRead($f)
            try { [BitConverter]::ToString($sha.ComputeHash($s)) } finally { $s.Dispose() }
        }
        $sums[0] -eq $sums[1]
    } finally { $sha.Dispose() }
}

# The folder vodka.exe is in: `path` itself, its bin folder, or the folder of the file `path`.
function Get-VodkaFolder([string]$path) {
    if (-not $path) { return $null }
    $path = $path.Trim().Trim('"').TrimEnd('\')
    if ($path -match ':$') { $path += '\' }
    if (Test-Path -LiteralPath $path -PathType Leaf) { $path = Split-Path -LiteralPath $path }
    foreach ($d in $path, (Join-Path $path 'bin')) {
        if (Test-Path -LiteralPath (Join-Path $d 'vodka.exe') -PathType Leaf) { return (Get-Item -LiteralPath $d).FullName }
    }
    $null
}

function Get-GameFile([string]$path) {
    if (-not $path) { return $null }
    $path = $path.Trim().Trim('"').TrimEnd('\')
    if ($path -match ':$') { $path += '\' }
    if (Test-Path -LiteralPath $path -PathType Container) { $path = Join-Path $path $GameExe }
    if ((Split-Path -Leaf $path) -eq $GameExe -and (Test-Path -LiteralPath $path -PathType Leaf)) { return (Get-Item -LiteralPath $path).FullName }
    $null
}

# The launcher's settings name the folders of vodka and the game. They lie beside the launcher
# (portable) or in the user's settings folder.
function Read-Launcher([string[]]$folders) {
    foreach ($d in $folders) {
        if (-not $d) { continue }
        $file = Join-Path $d 'launcher-config.json'
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { continue }
        try { $c = [IO.File]::ReadAllText($file) | ConvertFrom-Json } catch { continue }
        if ($c.paths) { $c.paths }
    }
}

function Select-Folder([string]$title) {
    Add-Type -AssemblyName System.Windows.Forms
    $box = New-Object System.Windows.Forms.FolderBrowserDialog
    $box.Description = $title
    $box.ShowNewFolderButton = $false
    $top = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
    if ($box.ShowDialog($top) -eq 'OK') { $box.SelectedPath }
}

function Select-Game {
    Add-Type -AssemblyName System.Windows.Forms
    $box = New-Object System.Windows.Forms.OpenFileDialog
    $box.Title = "Choose your own $GameExe"
    $box.Filter = "$GameExe|$GameExe"
    $top = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
    if ($box.ShowDialog($top) -eq 'OK') { $box.FileName }
}

function Find-Vodka {
    foreach ($p in $Paths) { $d = Get-VodkaFolder $p; if ($d) { return $d } }
    $reg = (Get-ItemProperty -Path 'HKCU:\Software\VODKA' -ErrorAction SilentlyContinue).InstallDir
    $found = @()
    foreach ($l in @(Read-Launcher @((Join-Path $env:APPDATA 'app.skuza.vodka'), $reg))) { $found += Get-VodkaFolder $l.larpExe }
    $found += Get-VodkaFolder $reg
    $found += Get-VodkaFolder (Join-Path $env:LOCALAPPDATA 'VODKA')
    foreach ($d in ($found | Where-Object { $_ } | Select-Object -Unique)) {
        Say "Found vodka in: $d" White
        if ($Yes) { return $d }
        if ((Read-Host 'Use this folder? Press Enter for yes, or N to choose another').Trim() -notmatch '^n') { return $d }
    }
    if ($Yes) { Stop-Here 'No vodka folder found. Give its path: install.cmd "D:\path\to\vodka"' }
    while ($true) {
        Say 'Choose your vodka folder (the one with vodka.exe in it) in the window that opens.' White
        $chosen = Select-Folder 'Your vodka folder (the one with vodka.exe in it)'
        if (-not $chosen) { Stop-Here 'No folder chosen. Nothing was changed.' }
        $d = Get-VodkaFolder $chosen
        if ($d) { return $d }
        Say "There is no vodka.exe in $chosen" Yellow
    }
}

function Find-Game([string]$vodka) {
    foreach ($p in $Paths) { $g = Get-GameFile $p; if ($g) { return $g } }
    foreach ($l in @(Read-Launcher @($vodka, (Join-Path $env:APPDATA 'app.skuza.vodka')))) {
        $g = Get-GameFile $l.gameDir
        if ($g) { return $g }
    }
    if ($Yes) { Stop-Here "Your $GameExe was not found. Give its path too." }
    Say "Choose your own $GameExe in the window that opens." White
    $g = Get-GameFile (Select-Game)
    if (-not $g) { Stop-Here 'No game file chosen. Nothing was changed.' }
    $g
}

function Assert-NotRunning([string]$vodka) {
    $exe = Join-Path $vodka 'vodka.exe'
    foreach ($p in @(Get-Process -Name vodka -ErrorAction SilentlyContinue)) {
        $at = try { $p.Path } catch { $null }
        if (-not $at -or $at -eq $exe) { Stop-Here 'The game is running. Close it first, then run this again.' }
    }
}

# The menu key the player has: the line in evail-keys.ini, or F3.
function Get-MenuKey([string]$vodka) {
    $play = if ((Split-Path -Leaf $vodka) -eq 'bin') { Split-Path -LiteralPath $vodka } else { $vodka }
    $file = Join-Path $play 'evail-keys.ini'
    if (Test-Path -LiteralPath $file -PathType Leaf) {
        foreach ($line in [IO.File]::ReadAllLines($file)) { if ($line -match '^\s*menu key\s*=\s*(\S+)') { return $Matches[1] } }
    }
    'F3'
}

function Install-DriveHud {
    $newExe = Join-Path $PSScriptRoot 'vodka.exe'
    $pack = Join-Path $PSScriptRoot 'evail-pack.exe'
    foreach ($f in $newExe, $pack) {
        if (-not (Test-Path -LiteralPath $f -PathType Leaf)) { Stop-Here "$(Split-Path -Leaf $f) is missing. Unzip the whole download to a folder first, and check that your antivirus did not take it." }
    }
    $vodka = Find-Vodka
    $exe = Join-Path $vodka 'vodka.exe'
    $kept = Join-Path $vodka 'vodka.exe.original'
    $bin = Join-Path $vodka 'evail.bin'
    Assert-NotRunning $vodka
    # vodka.exe names no version; the launcher beside it does, and both are updated together.
    $launcher = Join-Path $vodka 'vodka-launcher.exe'
    if (Test-Path -LiteralPath $launcher -PathType Leaf) {
        $has = (Get-Item -LiteralPath $launcher).VersionInfo.FileVersion
        if ($has -and $has -notmatch ('^' + [regex]::Escape($VodkaVersion) + '(\.0)?$')) {
            Say "This DriveHUD is made for vodka v$VodkaVersion, and this folder has v$has." Yellow
            Say "Install vodka v$VodkaVersion first. If your vodka is newer, look for a newer DriveHUD." Yellow
            if ($Yes -or -not (Ask-YesNo 'Install anyway? It may not work.')) { Stop-Here 'Nothing was changed.' }
        }
    }
    $game = Find-Game $vodka
    Say "vodka folder: $vodka"
    Say "game file:    $game"

    # Everything new is made beside the old files first: if a step fails, nothing has been changed.
    $tmpBin = "$bin.new"
    $tmpExe = "$exe.new"
    try {
        Say ''
        Say 'Making evail.bin from your game file ...' White
        # What it says is shown only when it fails. (With 'Stop', Windows' own PowerShell would take
        # the first line on its error stream for a failure of its own.)
        $ErrorActionPreference = 'Continue'
        $said = & $pack $game $tmpBin 2>&1 | ForEach-Object { "$_" }
        $ErrorActionPreference = 'Stop'
        if ($LASTEXITCODE -ne 0) { Stop-Here "evail.bin could not be made. Nothing was changed.`n$($said -join "`n")" }
        Copy-Item -LiteralPath $newExe -Destination $tmpExe -Force

        if (Test-DriveHud $exe) {
            if (-not (Test-Path -LiteralPath $kept)) { Say "Note: there is no vodka.exe.original here, so uninstall.cmd can't put vodka's own vodka.exe back." Yellow }
        } else {
            if ((Test-Path -LiteralPath $kept) -and -not (Test-SameFile $kept $exe)) {
                # From an older vodka: the one in use now is the one to go back to.
                Move-Item -LiteralPath $kept -Destination "$kept.old" -Force
            }
            Copy-Item -LiteralPath $exe -Destination $kept -Force
            Say "vodka's own vodka.exe is kept as vodka.exe.original"
        }
        Move-Item -LiteralPath $tmpBin -Destination $bin -Force
        Move-Item -LiteralPath $tmpExe -Destination $exe -Force
    } finally {
        foreach ($f in $tmpBin, $tmpExe) { if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -Force } }
    }
    $key = Get-MenuKey $vodka
    Say ''
    Say "Done. Start vodka as usual and get in a vehicle: the speedometer shows." Green
    Say "$key opens the menu (on a controller: hold the right stick in, then press d-pad down)." Green
    Say "evail.bin holds a few bytes of your own game file: don't share it."
    Say 'After a vodka update, get the DriveHUD for that version. uninstall.cmd takes DriveHUD out again.'
}

function Uninstall-DriveHud {
    $vodka = Find-Vodka
    $exe = Join-Path $vodka 'vodka.exe'
    $kept = Join-Path $vodka 'vodka.exe.original'
    $bin = Join-Path $vodka 'evail.bin'
    Assert-NotRunning $vodka
    $ours = Test-DriveHud $exe
    if (-not $ours -and -not (Test-Path -LiteralPath $bin)) { Stop-Here "DriveHUD is not in $vodka. Nothing was changed." }
    if (-not (Ask-YesNo "Take DriveHUD out of $vodka ?")) { if (-not $Yes) { Stop-Here 'Nothing was changed.' } }
    if ($ours -and (Test-Path -LiteralPath $kept) -and -not (Test-DriveHud $kept)) {
        Move-Item -LiteralPath $kept -Destination $exe -Force
        Say "vodka's own vodka.exe is back."
    } elseif ($ours) {
        Say "There is no vodka.exe.original to put back. vodka works as it is now, without DriveHUD." Yellow
        Say "To get vodka's own vodka.exe back, install vodka v$VodkaVersion again." Yellow
    } else {
        Say "vodka.exe is vodka's own already: left as it is."
    }
    if (Test-Path -LiteralPath $bin) { Remove-Item -LiteralPath $bin -Force; Say 'evail.bin is deleted.' }
    Say ''
    Say 'Done. DriveHUD is out. Your own keys are still in evail-keys.ini, if you install it again.' Green
}

$code = 0
Say ''
Say "Evail's DriveHUD for vodka v$VodkaVersion" Cyan
Say ''
try {
    if ($Do -eq 'install') { Install-DriveHud } else { Uninstall-DriveHud }
} catch [InvalidOperationException] {
    Say ''; Say $_.Exception.Message Yellow; $code = 1
} catch {
    Say ''; Say "It stopped: $($_.Exception.Message)" Red
    Say 'If it says that access is denied: close the game and the vodka launcher, and try again.' Yellow
    $code = 1
}
exit $code
