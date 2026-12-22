//! larp's and larp-more-better's own keys (the port's program is `larp.exe` there): larp-more-better
//! keeps them in `lmb.toml`, which its launcher names with `--config`; without that they are in
//! `controls.ini` (what F10 writes), over a `bindings.ini`. The names, the built-in keys and the
//! profiles (Modern, Vodka, Classic) are larp-more-better v0.8.1's (`gameinput/mouse.rs`,
//! GPL-3.0-or-later). Without this the menu asked about the wrong keys there, and the key panel
//! showed H for the headlights where that is no key at all.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{Bindings, CONTROLS};

/// A line of the file: vodka's name for the control it is, its own names, and its keys in the
/// Modern (built-in), Vodka and Classic profiles.
struct Row(&'static str, &'static [&'static str], [&'static str; 3]);

const fn same(control: &'static str, names: &'static [&'static str], keys: &'static str) -> Row {
    Row(control, names, [keys, keys, keys])
}

const ROWS: &[Row] = &[
    same("MoveUp", &["move_up", "moveup"], "W"),
    same("MoveDown", &["move_down", "movedown"], "S"),
    same("MoveLeft", &["move_left", "moveleft"], "A"),
    same("MoveRight", &["move_right", "moveright"], "D"),
    same("RT", &["shoot_key", "rt"], "X"),
    same("LT", &["aim_key", "lt"], "Z"),
    Row("A", &["sprint", "a"], ["Shift", "Space", "Space"]),
    same("A", &["confirm"], "Enter"),
    Row("B", &["reload", "b"], ["R", "Ctrl, Backspace", "Ctrl"]),
    same("B", &["cancel"], "Backspace"),
    Row("X", &["jump", "x"], ["Space", "E", "Mouse3, B"]),
    same("X", &["melee"], "none"),
    Row("Y", &["enter_vehicle", "y"], ["F", "F", "F, E"]),
    same("LB", &["weapon_wheel", "lb"], "Tab"),
    same("RB", &["cover", "rb"], "Q"),
    Row("LS", &["crouch", "ls", "walkrunsprint", "walk_run_sprint"], ["Ctrl", "Shift", "Shift"]),
    same("RS", &["look_behind", "rs"], "C"),
    same("Focus", &["focus"], "CapsLock"),
    same("Menu", &["menu", "start"], "Esc"),
    same("Menu", &["pause"], "P"),
    Row("Menu", &["map"], ["M", "none", "none"]),
    Row("View", &["view", "back", "select"], ["V", "V, M", "V, M"]),
    Row("DpadUp", &["dpad_up", "dpadup"], ["Up", "Up, T", "Up, T"]),
    same("DpadDown", &["dpad_down", "dpaddown"], "Down"),
    same("DpadLeft", &["dpad_left", "dpadleft"], "Left"),
    same("DpadRight", &["dpad_right", "dpadright"], "Right"),
    Row("DpadRight", &["interact"], ["E", "none", "none"]),
    Row("DpadLeft", &["radio_wheel"], ["none", "Q", "Q"]),
    Row("Horn", &["horn", "input_veh_horn"], ["none", "G", "G"]),
    same("Handbrake", &["handbrake", "input_veh_handbrake"], "Space"),
    Row("AircraftYawLeft", &["flight_yaw_left", "flightyawleft"], ["none", "Q, Num7", "Q, Num7"]),
    Row("AircraftYawRight", &["flight_yaw_right", "flightyawright"], ["none", "E, Num9", "E, Num9"]),
    Row("AircraftPitchForward", &["flight_pitch_down", "flightpitchdown"], ["none", "W, Num8", "W, Num8"]),
    Row("AircraftPitchBack", &["flight_pitch_up", "flightpitchup"], ["none", "S, Num5", "S, Num5"]),
    Row("AircraftRollLeft", &["flight_roll_left", "flightrollleft"], ["none", "A, Num4", "A, Num4"]),
    Row("AircraftRollRight", &["flight_roll_right", "flightrollright"], ["none", "D, Num6", "D, Num6"]),
    Row("AircraftFire", &["flight_fire", "flightfire"], ["none", "Space, Num0", "Space, Num0"]),
    Row("AircraftGear", &["flight_gear", "flightgear"], ["none", "G", "G"]),
    Row("Headlights", &["headlights", "input_veh_headlight_next"], ["none", "H", "H"]),
    Row("RightStickMouse", &["right_stick_mouse", "rightstickmouse"], ["Alt", "none", "Alt"]),
];

/// The second keys of a pad button, which larp-more-better leaves out where `bindings.ini` names
/// that button or the key: name, the button's own names, the key.
const SECOND: [(&str, &[&str], &str); 5] = [
    ("interact", &[], "E"),
    ("map", &["view", "back", "select"], "M"),
    ("confirm", &["a", "sprint"], "Enter"),
    ("cancel", &["b", "reload"], "Backspace"),
    ("pause", &["menu", "start"], "P"),
];

/// The files the keys come from, those that are there: `lmb.toml` alone, or `bindings.ini` and
/// `controls.ini`. `None`: the program isn't larp.
pub fn files() -> Option<Vec<PathBuf>> {
    let exe = std::env::current_exe().ok()?;
    if !exe.file_stem().is_some_and(|n| n.eq_ignore_ascii_case("larp")) {
        return None;
    }
    if let Some(toml) = named_config(std::env::args_os().skip(1), std::env::var_os("LARP_CONFIG")) {
        return Some(vec![toml]);
    }
    let bin = exe.parent()?;
    let data = std::env::var_os("LARP_DATA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    let find = |vars: &[&str], name: &str| {
        let named = vars.iter().filter_map(std::env::var_os).filter(|v| !v.is_empty()).map(PathBuf::from);
        let beside = [bin.parent(), Some(bin), data.as_deref()].into_iter().flatten().map(|d| d.join(name));
        named.chain(beside).find(|p| p.is_file())
    };
    Some([find(&["LARP_BINDINGS_INI", "LARP_MNK_BINDINGS"], "bindings.ini"), find(&["LARP_CONTROLS_INI"], "controls.ini")].into_iter().flatten().collect())
}

/// The `lmb.toml` the program was started with: `--config FILE`, or `LARP_CONFIG`.
fn named_config(args: impl Iterator<Item = std::ffi::OsString>, env: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let mut args = args.skip_while(|a| a != "--config");
    let named = args.next().and_then(|_| args.next());
    named.or(env).filter(|p| !p.is_empty()).map(PathBuf::from).filter(|p| p.is_file())
}

/// The keys these files (path, text) give.
pub fn read(files: &[(PathBuf, String)]) -> Bindings {
    let (mut base, mut over) = (HashMap::new(), HashMap::new());
    for (path, text) in files {
        let is = |name: &str| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name));
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")) {
            toml(text, &mut base, &mut over);
        } else if is("bindings.ini") || named_bindings(path) {
            base = lines(text);
        } else {
            over = lines(text);
        }
    }
    merged(base, over)
}

fn named_bindings(path: &Path) -> bool {
    ["LARP_BINDINGS_INI", "LARP_MNK_BINDINGS"].iter().any(|v| std::env::var_os(v).is_some_and(|p| Path::new(&p) == path))
}

/// `name = value` lines, the names in small letters; comments and `@ ACTION` taken off.
fn lines(text: &str) -> HashMap<String, String> {
    text.trim_start_matches('\u{FEFF}')
        .lines()
        .filter_map(|l| l.split([';', '#']).next()?.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.split('@').next().unwrap_or("").trim().to_owned()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

/// `[controls]` and `[controls.bindings]` of an `lmb.toml`.
fn toml(text: &str, base: &mut HashMap<String, String>, over: &mut HashMap<String, String>) {
    let mut section = String::new();
    let (mut controls, mut bindings) = (HashMap::new(), HashMap::new());
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[') {
            section = name.split(']').next().unwrap_or("").trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        let v = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v.split('#').next().unwrap_or("").trim(),
        };
        let into = match section.as_str() {
            "controls" => &mut controls,
            "controls.bindings" => &mut bindings,
            _ => continue,
        };
        into.insert(k.trim().trim_matches('"').to_ascii_lowercase(), v.to_owned());
    }
    if let Some(on) = controls.get("kbm_enabled") {
        over.insert("enabled".to_owned(), on.clone());
    }
    let profile = controls.get("preset").filter(|p| !p.is_empty()).cloned();
    // A file from before v0.7.1 kept the player's own keys in it when a built-in profile was picked.
    let clean = controls.get("bindings_rev").and_then(|r| r.parse::<i64>().ok()).unwrap_or(0) >= 2;
    if profile.as_deref().and_then(built_in).is_some() && !clean {
        *base = bindings;
    } else {
        over.extend(bindings);
    }
    if let Some(p) = profile {
        over.insert("profile".to_owned(), p);
    }
}

/// The number of a built-in profile's keys in a [`Row`].
fn built_in(name: &str) -> Option<usize> {
    match name.trim().to_ascii_lowercase().as_str() {
        "modern" | "default" => Some(0),
        "vodka" => Some(1),
        "classic" => Some(2),
        _ => None,
    }
}

/// `over` (F10's) over `base` (bindings.ini), and the profile's or the built-in keys for the rest.
fn merged(mut base: HashMap<String, String>, over: HashMap<String, String>) -> Bindings {
    let profile = over.get("profile").or_else(|| over.get("preset")).and_then(|p| built_in(p));
    if profile.is_some() || over.get("inherit_bindings").is_some_and(|v| v == "0") {
        base.clear();
    } else if !base.is_empty() {
        let has = |key: &str| base.values().any(|v| v.split(',').any(|k| k.trim().eq_ignore_ascii_case(key)));
        let left_out: Vec<&str> = SECOND
            .iter()
            .filter(|(name, button, key)| !base.contains_key(*name) && (button.iter().any(|b| base.contains_key(*b)) || has(key)))
            .map(|(name, _, _)| *name)
            .collect();
        for name in left_out {
            base.insert(name.to_owned(), "none".to_owned());
        }
    }
    let mut keys: Vec<(usize, Vec<String>)> = Vec::new();
    for Row(control, names, built) in ROWS {
        let Some(i) = CONTROLS.iter().position(|c| c.key == *control) else { continue };
        let of = |from: &HashMap<String, String>| names.iter().find_map(|n| from.get(*n)).cloned();
        let text = of(&over).or_else(|| of(&base)).unwrap_or_else(|| built[profile.unwrap_or(0)].to_owned());
        let more = super::key_list(&text);
        match keys.iter_mut().find(|(j, _)| *j == i) {
            Some((_, k)) => k.extend(more),
            None => keys.push((i, more)),
        }
    }
    let off = |v: &String| v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off");
    Bindings { enabled: !over.get("enabled").is_some_and(off), keys }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(files: &[(&str, &str)]) -> Bindings {
        read(&files.iter().map(|(p, t)| (PathBuf::from(p), (*t).to_owned())).collect::<Vec<_>>())
    }

    #[test]
    fn every_row_is_a_control() {
        assert!(ROWS.iter().all(|r| CONTROLS.iter().any(|c| c.key == r.0)));
    }

    #[test]
    fn without_a_file_the_headlights_have_no_key() {
        let b = from(&[]);
        assert_eq!(b.first_key("Headlights"), None);
        assert!(b.game_controls(b'H').is_empty() && b.game_controls(b'G').is_empty());
        assert_eq!(b.game_controls(b'E'), vec!["D-Pad Right / Interact"]);
        assert_eq!(b.game_controls(b'M'), vec!["Pause / Menu"]);
    }

    #[test]
    fn lmb_toml_gives_the_players_own_keys_and_the_profiles() {
        let own = "[controls]\nkbm_enabled = true\npreset = \"custom\"\nbindings_rev = 2\n\n[controls.bindings]\nheadlights = \"J\" # mine\ncover = \"Q, MOUSE5, B\"\ninteract = \"none\"\n[video]\nhorn = \"K\"\n";
        let b = from(&[("lmb.toml", own)]);
        assert_eq!(b.first_key("Headlights").as_deref(), Some("J"));
        assert_eq!(b.game_controls(b'B'), vec!["Cover / Car Fire"]);
        assert!(b.game_controls(b'E').is_empty() && b.game_controls(b'K').is_empty() && b.game_controls(b'H').is_empty());
        let vodka = from(&[("lmb.toml", "[controls]\npreset = \"vodka\"\nbindings_rev = 2\n[controls.bindings]\nheadlights = \"L\"\n")]);
        assert_eq!(vodka.first_key("Headlights").as_deref(), Some("L"));
        assert_eq!(vodka.first_key("AircraftGear").as_deref(), Some("G"));
        // An old file's left-over keys don't count under a built-in profile.
        let old = from(&[("lmb.toml", "[controls]\npreset = \"vodka\"\n[controls.bindings]\nheadlights = \"L\"\n")]);
        assert_eq!(old.first_key("Headlights").as_deref(), Some("H"));
        assert!(from(&[("lmb.toml", "[controls]\nkbm_enabled = false\n")]).game_controls(b'W').is_empty());
    }

    #[test]
    fn controls_ini_goes_over_bindings_ini() {
        let ini = ("bindings.ini", "Headlights = H\nView = M\nX = R @ ACTION\n");
        let b = from(&[ini]);
        assert_eq!(b.first_key("Headlights").as_deref(), Some("H"));
        assert_eq!(b.game_controls(b'M'), vec!["Map / View"], "not the menu's too");
        let over = from(&[ini, ("controls.ini", "headlights = U\njump = none\n")]);
        assert_eq!(over.first_key("Headlights").as_deref(), Some("U"));
        assert_eq!(over.game_controls(b'R'), vec!["Reload / Cancel"]);
        // A built-in profile leaves bindings.ini out altogether.
        assert_eq!(from(&[ini, ("controls.ini", "profile = modern\n")]).first_key("Headlights"), None);
        assert_eq!(from(&[ini, ("controls.ini", "profile = classic\n")]).first_key("AircraftGear").as_deref(), Some("G"));
    }

    #[test]
    fn the_config_is_the_one_named_at_the_start() {
        let here = std::env::current_exe().unwrap();
        let args = |a: &[&std::ffi::OsStr]| a.iter().map(|s| s.to_os_string()).collect::<Vec<_>>().into_iter();
        let (config, file) = (std::ffi::OsStr::new("--config"), here.as_os_str());
        assert_eq!(named_config(args(&[std::ffi::OsStr::new("game.exe"), config, file]), None), Some(here.clone()));
        assert_eq!(named_config(args(&[]), Some(here.clone().into())), Some(here.clone()));
        assert_eq!(named_config(args(&[config]), None), None);
        assert_eq!(named_config(args(&[config, std::ffi::OsStr::new("nowhere.toml")]), None), None);
    }
}
