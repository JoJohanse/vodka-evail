# Installs or removes Evail's DriveHUD. Started by install.cmd and uninstall.cmd; works with the
# PowerShell that comes with Windows. It changes nothing outside your vodka folder and needs no
# administrator rights.
#
#   install:   asks for your vodka folder (it looks for it first) and puts drivehud.dll in its mods
#              folder, as other vodka mods go. vodka.exe is not changed. Run it again to update.
#              Coming from DriveHUD 1.x (which replaced vodka.exe): puts vodka's own vodka.exe back
#              from vodka.exe.original and deletes evail.bin. Your keys and settings stay.
#   uninstall: takes drivehud.dll, and the folder and log it makes, out of the mods folder.
#
# A path can be given too (or dropped on install.cmd): the vodka folder. -Yes answers the
# questions with what was found.
param(
    [Parameter(Mandatory)][ValidateSet('install', 'uninstall')][string]$Do,
    [switch]$Yes,
    [Parameter(ValueFromRemainingArguments)][string[]]$Paths
)
$ErrorActionPreference = 'Stop'
$Version = '@VERSION@'
$Dll = 'drivehud.dll'
# Where it was turned off in the launcher's Mods tab (it renames the file).
$OffNames = @("$Dll.off", "$Dll.disabled")
# Only the vodka.exe of DriveHUD 1.x has this text in it.
$Mark = 'evail-keys.ini'

# A message for the player, without PowerShell's own red wall of text.
function Stop-Here([string]$text) { throw [InvalidOperationException]::new($text) }
function Say([string]$text, [string]$color = 'Gray') { Write-Host $text -ForegroundColor $color }

function Ask-YesNo([string]$question) {
    if ($Yes) { return $true }
    (Read-Host "$question [y/N]").Trim() -match '^(y|yes)$'
}

# Whether `path` is a folder that is there. (Join-Path stops the script for a path on a drive that
# is gone, such as the target of an old shortcut or a disk that was unplugged.)
function Test-Folder([string]$path) {
    if (-not $path) { return $false }
    try { Test-Path -LiteralPath $path -PathType Container -ErrorAction Stop } catch { $false }
}

# Whether `file` is the vodka.exe of DriveHUD 1.x (and not vodka's own).
function Test-OldDriveHud([string]$file) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { return $false }
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($file))
    $text.IndexOf($Mark, [StringComparison]::Ordinal) -ge 0
}

# The folder vodka.exe is in: `path` itself, its bin folder, or the folder of the file `path`.
function Get-VodkaFolder([string]$path) {
    if (-not $path) { return $null }
    $path = $path.Trim().Trim('"').TrimEnd('\')
    if ($path -match ':$') { $path += '\' }
    if (Test-Path -LiteralPath $path -PathType Leaf -ErrorAction SilentlyContinue) { $path = Split-Path -LiteralPath $path }
    if (-not (Test-Folder $path)) { return $null }
    foreach ($d in $path, (Join-Path $path 'bin')) {
        if (Test-Path -LiteralPath (Join-Path $d 'vodka.exe') -PathType Leaf) { return (Get-Item -LiteralPath $d).FullName }
    }
    $null
}

# The launcher's settings name the folder of vodka. They lie beside the launcher (portable) or in
# the user's settings folder.
function Read-Launcher([string[]]$folders) {
    foreach ($d in $folders) {
        if (-not (Test-Folder $d)) { continue }
        $file = Join-Path $d 'launcher-config.json'
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { continue }
        try { $c = [IO.File]::ReadAllText($file) | ConvertFrom-Json } catch { continue }
        if ($c.paths) { $c.paths }
    }
}

# A launcher unzipped by hand (portable) keeps its settings beside vodka-launcher.exe, which can be
# anywhere: its folder is found by a shortcut to it (desktop, Start menu) or by the launcher or the
# game running now. Folders that hold vodka-launcher.exe or vodka.exe.
function Get-LauncherFolders {
    $exes = @()
    foreach ($p in @(Get-Process -Name 'vodka-launcher', 'vodka' -ErrorAction SilentlyContinue)) {
        $at = try { $p.Path } catch { $null }
        if ($at) { $exes += $at }
    }
    $shell = try { New-Object -ComObject WScript.Shell } catch { $null }
    if ($shell) {
        $places = 'Desktop', 'CommonDesktopDirectory', 'Programs', 'CommonPrograms' | ForEach-Object { [Environment]::GetFolderPath($_) }
        foreach ($place in $places) {
            if (-not $place -or -not (Test-Path -LiteralPath $place -PathType Container)) { continue }
            foreach ($link in @(Get-ChildItem -LiteralPath $place -Filter '*.lnk' -Recurse -Depth 2 -ErrorAction SilentlyContinue)) {
                $target = try { $shell.CreateShortcut($link.FullName).TargetPath } catch { $null }
                if ($target) { $exes += $target }
            }
        }
    }
    foreach ($exe in $exes) {
        $d = try { Split-Path -Parent $exe } catch { $null }
        if (-not (Test-Folder $d)) { continue }
        if ((Test-Path -LiteralPath (Join-Path $d 'vodka-launcher.exe') -PathType Leaf) -or (Test-Path -LiteralPath (Join-Path $d 'vodka.exe') -PathType Leaf)) { $d }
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

function Find-Vodka {
    foreach ($p in $Paths) { $d = Get-VodkaFolder $p; if ($d) { return $d } }
    # A folder given that is not vodka's: say so, never go on to another one.
    if ($Paths) { Stop-Here "There is no vodka.exe in $($Paths -join ', ') (nor in its bin folder). Nothing was changed." }
    $reg = (Get-ItemProperty -Path 'HKCU:\Software\VODKA' -ErrorAction SilentlyContinue).InstallDir
    $launchers = @(Get-LauncherFolders | Select-Object -Unique)
    $found = @()
    # The vodka.exe the launcher starts comes first: it is the one in use.
    foreach ($l in @(Read-Launcher (@((Join-Path $env:APPDATA 'app.skuza.vodka'), $reg) + $launchers))) { $found += Get-VodkaFolder $l.larpExe }
    $found += Get-VodkaFolder $reg
    $found += Get-VodkaFolder (Join-Path $env:LOCALAPPDATA 'VODKA')
    foreach ($d in $launchers) { $found += Get-VodkaFolder $d }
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

# What DriveHUD 1.x put in the vodka folder: its vodka.exe (vodka's own back, when it was kept) and evail.bin.
function Remove-OldDriveHud([string]$vodka) {
    $exe = Join-Path $vodka 'vodka.exe'
    $kept = Join-Path $vodka 'vodka.exe.original'
    $bin = Join-Path $vodka 'evail.bin'
    if (Test-OldDriveHud $exe) {
        if ((Test-Path -LiteralPath $kept -PathType Leaf) -and -not (Test-OldDriveHud $kept)) {
            Move-Item -LiteralPath $kept -Destination $exe -Force
            Say "vodka's own vodka.exe is back (DriveHUD 1.x had replaced it)."
        } else {
            Say "vodka.exe is still the one from DriveHUD 1.x (there is no vodka.exe.original to put back)." Yellow
            Say "It works as it is. To get vodka's own back, install or update vodka in its launcher." Yellow
        }
    }
    if (Test-Path -LiteralPath $bin -PathType Leaf) {
        Remove-Item -LiteralPath $bin -Force
        Say 'evail.bin (from DriveHUD 1.x) is deleted: it is not needed any more.'
    }
}

function Install-DriveHud {
    $new = Join-Path $PSScriptRoot $Dll
    if (-not (Test-Path -LiteralPath $new -PathType Leaf)) { Stop-Here "$Dll is missing. Unzip the whole download to a folder first, and check that your antivirus did not take it." }
    $vodka = Find-Vodka
    Assert-NotRunning $vodka
    Say "vodka folder: $vodka"
    # vodka loads every .dll in this folder, as it does other mods.
    $mods = Join-Path $vodka 'mods'
    New-Item -ItemType Directory -Force -Path $mods | Out-Null
    $target = Join-Path $mods $Dll
    $off = $null
    if (-not (Test-Path -LiteralPath $target)) {
        $off = $OffNames | ForEach-Object { Join-Path $mods $_ } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
        if ($off) { $target = $off }
    }
    # The new file beside the old one first: if the copy fails, nothing has been changed.
    $tmp = "$target.new"
    try {
        Copy-Item -LiteralPath $new -Destination $tmp -Force
        Move-Item -LiteralPath $tmp -Destination $target -Force
    } finally {
        if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force }
    }
    Say "DriveHUD $Version is in $mods"
    Remove-OldDriveHud $vodka
    $key = Get-MenuKey $vodka
    Say ''
    if ($off) {
        Say "Done, but DriveHUD is turned off in the launcher's Mods tab: turn it on there to use it." Yellow
    } else {
        Say 'Done. Start vodka as usual and get in a vehicle: the speedometer shows.' Green
    }
    Say "$key opens the menu (on a controller: hold the right stick in, then press d-pad down)." Green
    Say "It works beside other mods, and goes on working after a vodka update. The launcher's Mods tab turns it on and off."
    Say 'uninstall.cmd takes it out again.'
}

function Uninstall-DriveHud {
    $vodka = Find-Vodka
    Assert-NotRunning $vodka
    $mods = Join-Path $vodka 'mods'
    $files = @($Dll) + $OffNames + @('DriveHUD.log') | ForEach-Object { Join-Path $mods $_ } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf }
    $folder = Join-Path $mods 'drivehud'
    $old = (Test-OldDriveHud (Join-Path $vodka 'vodka.exe')) -or (Test-Path -LiteralPath (Join-Path $vodka 'evail.bin'))
    if (-not $files -and -not (Test-Path -LiteralPath $folder) -and -not $old) { Stop-Here "DriveHUD is not in $vodka. Nothing was changed." }
    if (-not (Ask-YesNo "Take DriveHUD out of $vodka ?")) { Stop-Here 'Nothing was changed.' }
    foreach ($f in $files) { Remove-Item -LiteralPath $f -Force }
    # The folder DriveHUD makes for the part of it that runs in the game: only that part is in it.
    if (Test-Path -LiteralPath $folder) {
        Get-ChildItem -LiteralPath $folder -File -Filter 'zrox_speedometer*.dll' | Remove-Item -Force
        if (-not (Get-ChildItem -LiteralPath $folder -Force)) { Remove-Item -LiteralPath $folder -Force }
    }
    # Where that part and the log are when the mods folder could not be written in.
    $spare = [IO.Path]::Combine($env:LOCALAPPDATA, 'DriveHUD')
    if (Test-Folder $spare) {
        Get-ChildItem -LiteralPath $spare -File | Where-Object { $_.Name -like 'zrox_speedometer*.dll' -or $_.Name -eq 'DriveHUD.log' } | Remove-Item -Force
        if (-not (Get-ChildItem -LiteralPath $spare -Force)) { Remove-Item -LiteralPath $spare -Force }
    }
    if ($files) { Say "drivehud.dll is out of $mods" }
    Remove-OldDriveHud $vodka
    Say ''
    Say 'Done. DriveHUD is out. Your keys stay in evail-keys.ini and your settings in the game folder, if you install it again.' Green
}

$code = 0
Say ''
Say "Evail's DriveHUD $Version" Cyan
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
