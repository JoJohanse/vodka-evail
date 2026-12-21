# Evail's DriveHUD source

The part of DriveHUD that runs in the game, as a mod on the Z-ROX 0.2.7 runtime (GPL-3.0-or-later).
`drivehud.dll` (in `drivehud/`, one folder up) carries it and links it into the game when vodka starts.
See the README one folder up for how to build it.

- `crates/zrox`, `crates/zrox-rt`, `crates/zrox-layout`: the mod runtime and the game's layout tables.
- `mods/examples/speedometer`: DriveHUD's mod (what the vehicle is and does, its functions, the route, the menu's rows).
- `docs`: Z-ROX's notes on how the runtime works.

License: GPL-3.0-or-later, see `LICENSE`.
