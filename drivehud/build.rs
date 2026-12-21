// MinHook (BSD-2-Clause, minhook\LICENSE.txt), built into the DLL: DriveHUD's hooks on DXGI's
// presentation and on vodka's key reading go in as ViceHook's do, so they chain in either order.
// The DriveHUD mod (the zrox speedometer) is built into the DLL too: DRIVEHUD_MOD_DLL and
// DRIVEHUD_MOD_CONFIG name another build of it (a test build), else the one beside this tree.
fn main() {
    println!("cargo:rerun-if-changed=minhook");
    cc::Build::new()
        .files(["minhook/src/buffer.c", "minhook/src/hook.c", "minhook/src/trampoline.c", "minhook/src/hde/hde64.c"])
        .include("minhook/include")
        .warnings(false)
        .compile("minhook");
    let here = env!("CARGO_MANIFEST_DIR");
    for (var, out, default) in [
        ("DRIVEHUD_MOD_DLL", "DRIVEHUD_MOD_DLL_PATH", "../evail/mods/examples/speedometer/target/x86_64-pc-windows-msvc/release/zrox_speedometer.dll"),
        ("DRIVEHUD_MOD_CONFIG", "DRIVEHUD_MOD_CONFIG_PATH", "../evail/mods/examples/speedometer/zrox.toml"),
    ] {
        println!("cargo:rerun-if-env-changed={var}");
        let p = std::env::var(var).unwrap_or_else(|_| format!("{here}/{default}"));
        println!("cargo:rerun-if-changed={p}");
        println!("cargo:rustc-env={out}={p}");
    }
}
