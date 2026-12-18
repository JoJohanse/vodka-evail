# Evail's DriveHUD

![Evail's DriveHUD](images/banner-speedometer.jpg)

**Evail's DriveHUD** (formerly **Evail Speedometer**) is a speedometer and GPS HUD mod for GTA VI on PC:
a speedometer in four styles, your GPS route next to it and out in the world, a key panel for the
vehicle's functions and a small settings menu of its own (F4). It is built into
[vodka](https://github.com/skuza-oss/vodka) v0.7.7.

It is not a mod menu: no spawning and no cheats, only what you see while driving and the vehicle's own functions.

![Four styles](images/gallery-7-styles.jpg)

![Looks like the minimap, by day and by night](images/gallery-1-speedometer.jpg)

![Your GPS route, out in the world](images/gallery-6-route.jpg)

![A dial for every vehicle](images/gallery-4-vehicles.jpg)

![Steps aside for the game's choices](images/gallery-5-choices.jpg)

![A small F4 menu](images/gallery-2-speedometer-menu.jpg)

![Your own keys](images/gallery-3-own-keys.jpg)

## What it does

- **Speedometer** while you're in a vehicle: a dial for each kind of vehicle
  (car, motorcycle, bicycle, boat, plane, helicopter ...), with gear and RPM in cars.
- **Four styles**: *Standard* (a dial), *Minimal* (the numbers and the lamps that are on),
  *Dashboard* (two round dials, speed and RPM, with the lamps between them) and *Windshield* (no box,
  only light on the glass).
- **Your GPS route**, in the colour it has on the map:
  - *Route in HUD* (on from the start): the next turn, how far it is, and how far is left to the goal.
  - *Route in world* (off from the start): a row of big arrows at every turn, as in the game's
    own races: it starts at the edge of the road you come in on and sweeps round the corner. A pin
    stands up in the air at the goal. The faster you drive, the earlier the arrows come up.
- **Looks like the game's own minimap**: the same frosted glass, corners and light frame, with the
  map's light colours by day and its dark ones by night.
- **Never in the way of the game's own choices**: when the game shows something in that corner
  (Drink, Throw, Put away, phone buttons), the speedometer fades toward its right side
  and the choices are drawn on top of it. When a whole card or message covers the corner, it goes
  away until that is gone.
- **Readable in races**: while a race shows its lap, place and time in the lower right corner, the
  speedometer stands whole right above them, and goes back down after the race.
- **Hidden in cutscenes**, with the key panel, and back when the cutscene is over.
- **Hidden in first person**, where the vehicle has a dashboard of its own. You can turn this off.
- **Clean screen**: hides everything the mod draws, for pictures and video. Give it your own key with Tab.
- **km/h or mph**.
- **Where and how big**: lower right (the default), lower middle or right middle, at 80, 100, 125
  or 150 %. It scales with the screen height, so it fits 1080p, 1440p, 4K and ultrawide alike.
- **Key panel** above the speedometer: an icon and a keycap for each vehicle function that has a
  key (high beams, hazard lights, windows, trunk, hood, lock, engine), lit while it is on, plus the
  game's own headlight key.
- **A small menu (F4)** in the speedometer's own look, just above it (or beside it, where there is
  no room above). On a controller: hold the **right stick** in and press **d-pad down**.
  - Speedometer on or off
  - Key panel on or off
  - Style: Standard, Minimal, Dashboard or Windshield
  - Units: km/h or mph
  - Position: lower right, lower middle or right middle
  - Size: small, normal, large or extra large
  - Hide in first person
  - Route in HUD, Route in world
  - Clean screen
  - The seven vehicle functions: Enter switches one, **Tab** gives it your own key
  - Your choices are kept for the next time you start the game, in `mods\evail-speedometer\store.txt` next to `game_scarlett_master.exe`
- **Your own keys**: go to a function's row, press **Tab**, then the key. The keys are kept in
  `evail-keys.ini`, next to vodka's `bindings.ini`.
  - **Another key for the menu**: if another mod also uses F4, open `evail-keys.ini` and change (or add)
    the line `Menu key = F4` to another key, such as `Menu key = F3`. Then start the game again.
  - On the first start, the functions get the keys **1 to 7**, but only the ones your
    `bindings.ini` leaves free.
  - If a key is already used in your `bindings.ini`, the menu says what it does in the game and
    asks you to press it again before taking it.
- **Aim speed follows the zoom** (in the vodka patch): the mouse slows down in scopes and focus.

## Before you start

- This works only in **vodka v0.7.7** with the `vodka.exe` from this repository (the download or your own build). The patch in `vodka/` changes vodka's own code to load DriveHUD and draw it, so it does not work in other ports or other vodka versions as it is.
- **Single player only.**
- You need **your own game files** (build 1.0.2.1), dumped from your own console. Nothing from the game is in this repository. `evail.bin` is made on your PC from your own `game_scarlett_master.exe` and holds a few bytes of it, so don't share it.

## Download (no building)

1. Install vodka v0.7.7 the normal way from [its releases](https://github.com/skuza-oss/vodka/releases), and check that the game runs.
2. Download the zip from this repository's [Releases](https://github.com/evaildev/vodka-evail/releases) and unzip it.
3. Drag your own `game_scarlett_master.exe` (or the folder it is in) onto `make-evail-bin.cmd`. It makes `evail.bin` next to it.
4. In your vodka folder, rename `vodka.exe` to `vodka.exe.original`. Then copy `vodka.exe` and `evail.bin` from the unzipped folder into it.
5. Start vodka as usual and get in a vehicle. **F4** opens the menu (on a controller: right stick held in + d-pad down).

The download has no game files and no `evail.bin`: `evail-pack.exe` makes it on your PC from your own game file. Its `vodka.exe` is vodka v0.7.7 built from this repository with `.\build.ps1 -Release`, and `SHA256SUMS.txt` lists the checksums.

## Build it yourself

1. Install vodka v0.7.7 the normal way from [its releases](https://github.com/skuza-oss/vodka/releases), and check that the game runs.
2. Install [Git](https://git-scm.com), [Rust](https://rustup.rs) and the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (the C++ workload).
3. In PowerShell, in this folder:
   ```powershell
   .\build.ps1 -Game "D:\path\to\game_scarlett_master.exe"
   ```
   It clones vodka v0.7.7, applies the patch, builds `vodka.exe`, builds DriveHUD and makes `evail.bin`. It takes 10 to 30 minutes and about 15 GB of free space.
4. Copy `out\vodka.exe` and `out\evail.bin` next to the `vodka.exe` of your vodka install. Keep a copy of the original `vodka.exe`.
5. Start vodka as usual and get in a vehicle. **F4** opens the menu (on a controller: right stick held in + d-pad down).

Updating from an older version, also from Evail Speedometer? Replace both files: `vodka.exe` and `evail.bin` (make a new one). Your settings and keys are kept.

To remove it, put the original `vodka.exe` back and delete `evail.bin`. To start once without it, set `LARP_EVAIL=0`.

## Keys in the menu

| Key | Controller | Does |
|---|---|---|
| F4 (or your `Menu key`) | Right stick held in + d-pad down | Open and close the menu |
| Up, Down | D-pad or left stick up, down | Move |
| Page Up, Page Down | LB, RB | Move a page |
| Enter | A | Switch the row |
| Esc | B | Close |
| Tab, then a key | | Give the highlighted function a key |
| Tab, then Backspace | | Take the function's key away |

Keys for the functions are set from the keyboard. While the menu is open, the game gets neither
the keyboard nor the controller.

## Known limits

- When the game renders its interface straight into a **4K (2160p) picture**, the speedometer cannot
  see what the game shows there: it stays as it is, on top of the game's choices and a race's lap and
  time, and hides while the vehicle menu is held open.

## Credits

- **Z-ROX 0.2.7** (GPL-3.0-or-later): the mod runtime DriveHUD runs on (`evail/`).
- **vodka** by skuza (GPL-3.0), a fork of **larp**: the port this builds on.
- **[CptnTrainer](https://github.com/CptnMathh/CptnTrainer)** by CptnMathh (GPL-3.0-or-later): the vehicle list and the way the game's commands are called.
- **[GPS Heads-Up Display](https://github.com/garuspl/gta6-gps-hud)** by garuspl, a mod for VISE that had the route as arrows on the road first: which of the game's own markers they are, and where the route lies in memory, were learned from it. No code from it is used here.
- **[MKTrainerVI](https://github.com/mikakod/MKTrainerVI)** by mikakod (GPL-3.0): how the game is asked whether the player is in first person.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak, which Z-ROX was built with.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

Not affiliated with, endorsed by or sponsored by Rockstar Games or Take-Two Interactive. Grand Theft Auto and GTA are their trademarks.
