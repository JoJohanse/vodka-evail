//! The vehicle's functions on keys: the menu's rows switch them, and the host's key panel above
//! the speedometer shows which of them are on (`zrox::speedo::Reading::functions`).
//!
//! What was switched here is kept for the vehicle it was switched on, and forgotten for another
//! one; the lock and the engine are read from the game.
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use zrox::{Error, Game, Result, Vehicle};

use crate::natives;

pub const HIGH_BEAM: u32 = 1;
pub const HAZARD: u32 = 2;
pub const WINDOWS: u32 = 4;
pub const TRUNK: u32 = 8;
pub const HOOD: u32 = 16;
pub const LOCKED: u32 = 32;
pub const ENGINE: u32 = 64;

/// What was switched on here, and the vehicle that is for: its address, and its place among the
/// game's vehicles with the count of how often that was used (the game gives a vehicle that is
/// gone's address to a new one, whose lamps would be on then).
static ON: AtomicU32 = AtomicU32::new(0);
static FOR: AtomicUsize = AtomicUsize::new(0);
static FOR_SLOT: AtomicU32 = AtomicU32::new(0);

fn switched(v: &Vehicle<'_>) -> u32 {
    let same = FOR.load(Ordering::Relaxed) == v.address() && FOR_SLOT.load(Ordering::Relaxed) == v.slot();
    if same { ON.load(Ordering::Relaxed) } else { 0 }
}

/// Switches `bit` for the vehicle the player is in. Whether it is on now.
pub fn toggle(g: &Game<'_>, bit: u32) -> Result<bool> {
    let me = g.player()?;
    let v = me.vehicle()?.ok_or(Error::Refused("you're not in a vehicle"))?;
    let h = v.handle()?;
    if bit == LOCKED {
        let locked = natives::door_lock_status(g, h).unwrap_or(1) >= 2;
        natives::set_doors_locked(g, h, !locked)?;
        return Ok(!locked);
    }
    let was = switched(&v);
    let now = was & bit == 0;
    match bit {
        HIGH_BEAM => natives::set_full_beam(g, h, now)?,
        HAZARD => {
            // Both indicators off first (a turn signal of the player's own), then the hazard
            // lights (2026-12-15: two indicator calls lit only the right side).
            let _ = natives::set_indicator(g, h, true, false);
            let _ = natives::set_indicator(g, h, false, false);
            natives::set_hazard_lights(g, h, now)?;
        }
        WINDOWS if now => natives::roll_down_windows(g, h)?,
        WINDOWS => {
            for i in 0..4 {
                natives::roll_up_window(g, h, i)?;
            }
        }
        TRUNK => natives::set_door(g, h, 5, now)?,
        HOOD => natives::set_door(g, h, 4, now)?,
        _ => return Err(Error::Refused("no such function")),
    }
    FOR.store(v.address(), Ordering::Relaxed);
    FOR_SLOT.store(v.slot(), Ordering::Relaxed);
    ON.store(if now { was | bit } else { was & !bit }, Ordering::Relaxed);
    Ok(now)
}

/// The functions on for `v`.
pub fn state(g: &Game<'_>, v: &Vehicle<'_>) -> u32 {
    let mut on = switched(v);
    if v.is_engine_on().unwrap_or(false) {
        on |= ENGINE;
    }
    if v.handle().ok().and_then(|h| natives::door_lock_status(g, h)).unwrap_or(0) >= 2 {
        on |= LOCKED;
    }
    on
}
