//! Game script commands the speedometer calls by hash, in the way of CptnTrainer
//! (https://github.com/CptnMathh/CptnTrainer, GPL-3.0-or-later). Hashes and argument layouts are
//! checked against the GTA VI NativeDB of ScriptHook VI
//! (https://github.com/modpapi/scripthook-vi, CC BY 4.0) for build 1.0.2.1, and present in
//! game_scarlett_master.exe 1.0.2.1 (native-skanner). An entity takes two argument slots, a
//! vector two (x|y, z), a float or bool one.

use zrox::commands::Args;
use zrox::{Error, Game, Result, ScriptHandle};

/// Calls `hash`; [`Error::NotFound`] when this build has no such command.
fn call(g: &Game<'_>, hash: u64, a: &Args) -> Result<()> {
    // SAFETY: every caller below builds exactly the arguments the NativeDB lists for `hash`.
    unsafe { g.call_by_hash(hash, a, 1) }.map(drop).ok_or(Error::NotFound)
}

/// `(entity, bool)`.
fn entity_bool(g: &Game<'_>, hash: u64, e: ScriptHandle, v: bool) -> Result<()> {
    let mut a = Args::new();
    a.handle(e).bool(v);
    call(g, hash, &a)
}

/// `(entity, slots...) -> float`, `None` when this build has no such command or the answer isn't a
/// number.
fn entity_to_f32(g: &Game<'_>, hash: u64, e: ScriptHandle, extra_bool: Option<bool>) -> Option<f32> {
    let mut a = Args::new();
    a.handle(e);
    if let Some(b) = extra_bool {
        a.bool(b);
    }
    // SAFETY: both callers pass the arguments the NativeDB lists for `hash`.
    let v = unsafe { g.call_by_hash(hash, &a, 1) }?.f32();
    v.is_finite().then_some(v)
}

/// The speedometer (2026-12-14): a vehicle's top speed in m/s, as the game estimates it.
pub fn vehicle_top_speed(g: &Game<'_>, veh: ScriptHandle) -> Option<f32> {
    entity_to_f32(g, 0x6EAD_60F4_01AD_0CBB, veh, None).filter(|v| *v > 1.0 && *v < 400.0) // GET_VEHICLE_ESTIMATED_MAX_SPEED
}

/// The speedometer (2026-12-14): metres from the entity down to the ground below it.
pub fn height_above_ground(g: &Game<'_>, e: ScriptHandle) -> Option<f32> {
    entity_to_f32(g, 0x5F70_9C16_F2C4_A451, e, Some(true)) // GET_ENTITY_HEIGHT_ABOVE_GROUND
}

// The key panel's vehicle functions (2026-12-14). Hashes and arguments from the same NativeDB;
// the names marked "guessed" are its guesses (62 % right in its own tests), so each was tried in
// the game before it got a key.

/// High beams on or off (guessed: SET_VEHICLE_FULLBEAM).
pub fn set_full_beam(g: &Game<'_>, veh: ScriptHandle, on: bool) -> Result<()> {
    entity_bool(g, 0x9408_EC23_8C9C_66B2, veh, on)
}

/// One indicator (`left`, else right) on or off (guessed: SET_VEHICLE_INDICATOR_LIGHTS, where
/// GTA V's 1 is the left).
pub fn set_indicator(g: &Game<'_>, veh: ScriptHandle, left: bool, on: bool) -> Result<()> {
    let mut a = Args::new();
    a.handle(veh).bool(left).bool(on);
    call(g, 0x1561_A233_A564_614A, &a)
}

/// The hazard lights on or off (2026-12-15: unnamed in the NativeDB, `_0x88638E3B8C6873BA`). Why
/// this one: only the right indicator lit from two `set_indicator` calls (the game keeps
/// one side at a time), and this handler, the first after SET_VEHICLE_HAS_UNBREAKABLE_LIGHTS in the
/// name-sorted table (where a SET_VEHICLE_HAZARD_LIGHTS would sort), sets a bool on the same lights
/// component as the indicators, and the property it sets is the one stored right next to theirs.
pub fn set_hazard_lights(g: &Game<'_>, veh: ScriptHandle, on: bool) -> Result<()> {
    entity_bool(g, 0x8863_8E3B_8C68_73BA, veh, on)
}

/// All windows down (guessed: ROLL_DOWN_WINDOWS).
pub fn roll_down_windows(g: &Game<'_>, veh: ScriptHandle) -> Result<()> {
    let mut a = Args::new();
    a.handle(veh);
    call(g, 0x96BA_A334_B9DD_FC73, &a)
}

/// Window `i` up (guessed: ROLL_UP_WINDOW).
pub fn roll_up_window(g: &Game<'_>, veh: ScriptHandle, i: i32) -> Result<()> {
    let mut a = Args::new();
    a.handle(veh).i32(i);
    call(g, 0xDA11_EA31_D6B9_4BA3, &a)
}

/// Door `door` (0..3 the doors, 4 the hood, 5 the trunk) opened or shut, not at once
/// (SET_VEHICLE_DOOR_OPEN / SET_VEHICLE_DOOR_SHUT).
pub fn set_door(g: &Game<'_>, veh: ScriptHandle, door: i32, open: bool) -> Result<()> {
    let mut a = Args::new();
    if open {
        a.handle(veh).i32(door).bool(false).bool(false);
        call(g, 0x5B98_DBED_AAF3_1C6D, &a)
    } else {
        a.handle(veh).i32(door).bool(false);
        call(g, 0xE02F_15F6_95C3_DB46, &a)
    }
}

/// The doors locked (2) or unlocked (1) (SET_VEHICLE_DOORS_LOCKED).
pub fn set_doors_locked(g: &Game<'_>, veh: ScriptHandle, locked: bool) -> Result<()> {
    let mut a = Args::new();
    a.handle(veh).i32(if locked { 2 } else { 1 });
    call(g, 0xF8A2_AA26_6908_7595, &a)
}

/// The doors' lock status, 2 and up locked (GET_VEHICLE_DOOR_LOCK_STATUS).
pub fn door_lock_status(g: &Game<'_>, veh: ScriptHandle) -> Option<i32> {
    let mut a = Args::new();
    a.handle(veh);
    // SAFETY: the arguments the NativeDB lists.
    Some(unsafe { g.call_by_hash(0xB0DB_962C_3798_02EB, &a, 1) }?.i32())
}
