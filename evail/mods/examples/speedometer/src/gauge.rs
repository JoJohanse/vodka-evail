//! The speedometer's reading. As often as the game lets it: what the player sits in (its kind from
//! the vehicle roster, vehicle_kinds.rs, its name from the game, its top speed from
//! GET_VEHICLE_ESTIMATED_MAX_SPEED) and what it does (speed, gear and revs, height above the
//! ground, climb, heading, reversing), for the host to draw a gauge of that kind. On foot and in
//! cutscenes: hidden.
use alloc::string::String;
use alloc::vec::Vec;

use zrox::speedo::{self, Kind, Reading};
use zrox::{Flow, Game};

use crate::{natives, vehicle_kinds};

/// Helicopters by model name (the roster files them under aircraft, emergency or military).
const HELICOPTERS: [&str; 22] = [
    "buzzard", "maverick", "policemaverick", "supervolito", "swift", "volatus", "seasparrow", "valkyrie", "cargobob",
    "300h", "015a", "020", "akula", "annihilator", "savage", "hunter", "frogger", "havok", "sparrow", "skylift",
    "conada", "polmav",
];
/// Planes by model name (the rest of the aircraft are planes too; these are the military ones).
const PLANES: [&str; 6] = ["lazer", "titan", "volatol", "hydra", "besra", "jet"];
const JET_SKIS: [&str; 1] = ["seashark"];

/// What the timer keeps between readings.
#[derive(Default)]
pub struct State {
    kinds: Vec<(u64, usize)>,
    names: Vec<(u64, String)>,
    helicopters: Vec<u64>,
    planes: Vec<u64>,
    jet_skis: Vec<u64>,
    /// The vehicle model of the last reading, its kind, name and top speed.
    model: u64,
    kind: Option<Kind>,
    name: String,
    top: f32,
    /// How long a "plane" has hung in the air nearly still (then it is a helicopter).
    hovering_ms: u32,
    /// When the last reading was taken (ms; the timer runs as often as the game lets it).
    last_ms: u64,
    /// A cutscene played at the last reading.
    cutscene: bool,
}

impl State {
    fn learn(&mut self, g: &Game<'_>) {
        if self.kinds.is_empty() {
            self.kinds = vehicle_kinds::table();
            let keys = |names: &[&str]| names.iter().map(|n| vehicle_kinds::model_key(n)).collect::<Vec<u64>>();
            self.helicopters = keys(&HELICOPTERS);
            self.planes = keys(&PLANES);
            self.jet_skis = keys(&JET_SKIS);
        }
        if self.names.is_empty() {
            self.names = g
                .vehicle_models()
                .into_iter()
                .map(|m| (m.model.hash(), if m.name.is_empty() { m.label() } else { m.name }))
                .collect();
            self.names.sort_unstable_by_key(|e| e.0);
        }
    }

    fn kind_of(&self, model: u64) -> Kind {
        if self.helicopters.contains(&model) {
            return Kind::Helicopter;
        }
        if self.planes.contains(&model) {
            return Kind::Plane;
        }
        if self.jet_skis.contains(&model) {
            return Kind::JetSki;
        }
        let cat = match self.kinds.binary_search_by_key(&model, |e| e.0) {
            Ok(i) => self.kinds[i].1,
            Err(_) => vehicle_kinds::NOT_SORTED,
        };
        match vehicle_kinds::CATEGORIES[cat] {
            "Super cars" => Kind::SuperCar,
            "Race cars" => Kind::RaceCar,
            "Muscle cars" => Kind::MuscleCar,
            "SUVs" => Kind::Suv,
            "Off-road" => Kind::OffRoad,
            "City cars" => Kind::CityCar,
            "Motorcycles" => Kind::Motorcycle,
            "Bicycles" => Kind::Bicycle,
            "Trucks, vans & utility" => Kind::Truck,
            "Emergency" => Kind::Emergency,
            "Military" => Kind::Military,
            "Boats" => Kind::Boat,
            "Aircraft" => Kind::Plane,
            _ => Kind::Car,
        }
    }
}

/// One reading: the gauge for the vehicle the player is in, or hidden; `keys`: with the vehicle's
/// keys above it; `mph`: the speed in mph.
pub fn step(g: &Game<'_>, s: &mut State, on: bool, keys: bool, mph: bool) -> zrox::Result<Flow> {
    let now = g.now_ms();
    let dt = if s.last_ms == 0 { 100 } else { now.saturating_sub(s.last_ms).min(1000) as u32 };
    s.last_ms = now;
    let cutscene = g.cutscene_showing();
    if cutscene != s.cutscene {
        s.cutscene = cutscene;
        zrox::log!("speedometer: {}", if cutscene { "a cutscene plays, hidden" } else { "the cutscene is over" });
    }
    let me = if on && !cutscene { g.player().ok() } else { None };
    let vehicle = me.as_ref().and_then(|me| me.vehicle().ok().flatten());
    let Some(v) = vehicle else {
        speedo::show(None);
        s.hovering_ms = 0;
        return Ok(Flow::Continue);
    };
    let model = v.model()?.hash();
    let handle = v.handle()?;
    if s.kind.is_none() || model != s.model {
        s.learn(g);
        s.model = model;
        s.kind = Some(s.kind_of(model));
        s.name = match s.names.binary_search_by_key(&model, |e| e.0) {
            Ok(i) => s.names[i].1.clone(),
            Err(_) => String::new(),
        };
        s.top = natives::vehicle_top_speed(g, handle).unwrap_or(0.0);
        s.hovering_ms = 0;
        zrox::log!("speedometer: {:?} \"{}\" top {:.0} km/h", s.kind, s.name, s.top * 3.6);
    }
    let mut kind = s.kind.unwrap_or(Kind::Car);
    let velocity = v.velocity()?;
    let speed = velocity.length();
    let flying = matches!(kind, Kind::Helicopter | Kind::Plane);
    let height = if flying { natives::height_above_ground(g, handle).unwrap_or(f32::NAN) } else { f32::NAN };
    // A plane can't hang still in the air: one that does is a helicopter the name list missed.
    if kind == Kind::Plane && height > 4.0 && speed < 6.0 {
        s.hovering_ms += dt;
        if s.hovering_ms >= 1500 {
            kind = Kind::Helicopter;
            s.kind = Some(kind);
            s.helicopters.push(model);
            zrox::log!("speedometer: \"{}\" hovers, so it is a helicopter", s.name);
        }
    } else {
        s.hovering_ms = 0;
    }
    let forward = v.basis()?[1];
    let mut flags = 0;
    if v.is_engine_on().unwrap_or(false) {
        flags |= speedo::ENGINE_ON;
    }
    if height > 2.0 {
        flags |= speedo::IN_AIR;
    }
    if keys {
        flags |= speedo::KEY_HINTS;
    }
    if mph {
        flags |= speedo::MPH;
    }
    if velocity.dot(forward) < -0.5 {
        flags |= speedo::REVERSING;
    }
    // Heading in radians, 0 north and counter-clockwise; the compass turns the other way.
    let mut heading = 360.0 - v.heading()?.to_degrees();
    while heading < 0.0 {
        heading += 360.0;
    }
    while heading >= 360.0 {
        heading -= 360.0;
    }
    let drivetrain = v.drivetrain();
    let r = Reading {
        speed,
        kind,
        top: s.top,
        height,
        altitude: v.position()?.z,
        climb: velocity.z,
        heading,
        // The game's gear 0 is reverse (the gauge's -1); bicycles, boats and aircraft have none.
        gear: drivetrain.map_or(i32::MIN, |(gear, _, _)| if gear == 0 { -1 } else { gear }),
        rpm: drivetrain.map_or(-1.0, |(_, rpm, _)| rpm),
        redline: drivetrain.map_or(0.0, |(_, _, redline)| redline),
        flags,
        functions: if keys { crate::functions::state(g, &v) } else { 0 },
        name: &s.name,
    };
    speedo::show(Some(&r));
    Ok(Flow::Continue)
}
