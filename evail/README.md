# Evail Speedometer source

The speedometer as a mod on the Z-ROX 0.2.7 runtime (GPL-3.0-or-later), changed for vodka.
See the README one folder up for how to build it.

- `crates/zrox`, `crates/zrox-rt`, `crates/zrox-layout`: the mod runtime and the game's layout tables.
- `crates/zrox-patch`: links the mod into the game image (used by `evail-pack`).
- `crates/evail-pack`: makes `evail.bin` from your own `game_scarlett_master.exe`.
- `mods/examples/speedometer`: the speedometer itself (what the vehicle is and does, its functions, the menu's rows).
- `docs`: Z-ROX's notes on how the runtime works.

License: GPL-3.0-or-later, see `LICENSE`.
