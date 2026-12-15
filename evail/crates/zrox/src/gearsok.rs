//! Test-only recorder (Evail 2026-12-14, gear and RPM on the speedometer). The
//! game has no script command for either, so a test drive records the vehicle the player sits in,
//! its entity and every vehicle component, ten times a second, and the frames are searched offline
//! for a field that steps like a gear and one that saws like the revs. Only while `gearsok.on` is in
//! Evail's mod folder (the test harness puts it there and takes it away).

use alloc::vec::Vec;

use zrox_rt::engine::{self, Pool};

use crate::{Error, Result, Vehicle};

/// The most bytes recorded of one region.
const MAX_REGION: usize = 0x4000;
/// The tag of the vehicle entity itself (components are tagged with their slot).
pub const TAG_ENTITY: u32 = 0x1000;

/// Appends one frame to `out`: `GSF1`, `u32 ms`, `f32 forward m/s`, `u32 flags`, `u32 regions`, then
/// per region `u32 tag`, `u32 size`, `u64 address` and its bytes. Returns how many regions.
pub fn frame(v: &Vehicle<'_>, ms: u32, forward: f32, flags: u32, out: &mut Vec<u8>) -> Result<usize> {
    let veh = v.live()?;
    // SAFETY: `live` checked the vehicle; the tables are read only after they matched the getters.
    let slots = unsafe { engine::vehicle_component_slots(veh) }.ok_or(Error::Refused("the component tables don't match"))?;
    let mut regions: Vec<(u32, usize, usize)> = Vec::new();
    let stride = Pool::Vehicles.stride();
    if stride != 0 {
        regions.push((TAG_ENTITY, veh, stride.min(MAX_REGION)));
    }
    for s in 0..slots {
        // SAFETY: as above.
        if let Some((a, len)) = unsafe { engine::vehicle_component(veh, s, slots) } {
            regions.push((s as u32, a, len.min(MAX_REGION)));
        }
    }
    out.extend_from_slice(b"GSF1");
    out.extend_from_slice(&ms.to_le_bytes());
    out.extend_from_slice(&forward.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(regions.len() as u32).to_le_bytes());
    for &(tag, a, len) in &regions {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&(len as u32).to_le_bytes());
        out.extend_from_slice(&(a as u64).to_le_bytes());
        // SAFETY: the entity's own pool slot, or one row of a component store, as the game sizes them.
        out.extend_from_slice(unsafe { core::slice::from_raw_parts(a as *const u8, len) });
    }
    Ok(regions.len())
}
