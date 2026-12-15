//! Evail Speedometer: a gauge for each kind of vehicle in the lower right corner, a key panel
//! above it for the vehicle's functions (high beams, hazard lights, windows, trunk, hood, lock,
//! engine), and a small menu for both. A Z-ROX mod: it reads the vehicle and switches its
//! functions in the game; the host (vodka with the Evail patch) draws the gauge, the panel and the
//! menu, in the gauge's look (`zrox::speedo::menu_look`).
//!
//! **F4** opens the menu: the speedometer and the key panel on or off, km/h or mph, and a row for
//! each vehicle function. Tab on a function's row gives it a key (the host keeps the keys in
//! `evail-keys.ini`); on the first start the functions get 1 to 7 where the game leaves them free.

#![no_std]

extern crate alloc;

mod functions;
mod gauge;
mod natives;
mod vehicle_kinds;

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use zrox::menu::{Event, Menu, MenuHandler, Page, Row};
use zrox::{Error, Flow, Game, Key, Mod, Result};

/// The speedometer shows in a vehicle.
static SPEEDO_ON: AtomicBool = AtomicBool::new(true);
/// The key panel shows above it.
static KEYS_ON: AtomicBool = AtomicBool::new(true);
/// The speed in mph (else km/h).
static MPH: AtomicBool = AtomicBool::new(false);

const MAIN: u32 = 0;
const ROW_SPEEDO: usize = 0;
const ROW_KEYS: usize = 1;
const ROW_UNITS: usize = 2;
const FIRST_FUNCTION: usize = 3;

/// The vehicle functions, in row order: the row's label (the host's key panel finds a function's
/// key by it), what it does, and its bit in `functions.rs`.
const FUNCTIONS: [(&str, &str, u32); 7] = [
    ("High beams", "Full beam on or off.", functions::HIGH_BEAM),
    ("Hazard lights", "Both indicators blinking, or off.", functions::HAZARD),
    ("Windows", "All windows down, or up again.", functions::WINDOWS),
    ("Trunk", "Opens or shuts the trunk.", functions::TRUNK),
    ("Hood", "Opens or shuts the hood.", functions::HOOD),
    ("Lock doors", "Locks or unlocks the doors.", functions::LOCKED),
    ("Engine", "Starts or stops the engine. A stopped engine stays off.", functions::ENGINE),
];

zrox::register!(register);

fn register(m: &mut Mod) {
    zrox::speedo::menu_look(1);
    m.menu(Key::F4, SpeedoMenu);
    m.on_unload(|_| {
        zrox::speedo::show(None);
        Ok(())
    });
    m.on_start(|g| {
        let store = g.store();
        SPEEDO_ON.store(store.get_bool("speedometer").unwrap_or(true), Relaxed);
        KEYS_ON.store(store.get_bool("key_panel").unwrap_or(true), Relaxed);
        MPH.store(store.get_bool("mph").unwrap_or(false), Relaxed);
        zrox::log!(
            "speedometer: {}, key panel: {}, {}",
            on_off(SPEEDO_ON.load(Relaxed)),
            on_off(KEYS_ON.load(Relaxed)),
            if MPH.load(Relaxed) { "mph" } else { "km/h" }
        );
        // As often as the game lets it: the gear and the revs change fast.
        let mut gauge = gauge::State::default();
        g.every(1, move |g| {
            if gauge::step(g, &mut gauge, SPEEDO_ON.load(Relaxed), KEYS_ON.load(Relaxed), MPH.load(Relaxed)).is_err() {
                zrox::speedo::show(None);
            }
            Ok(Flow::Continue)
        });
        Ok(())
    });
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The menu's one page.
fn rows() -> Vec<Row> {
    let mut rows = alloc::vec![
        Row::toggle("Speedometer", SPEEDO_ON.load(Relaxed))
            .description("A gauge made for what you drive: cars by class, motorcycles, bicycles, boats, jet skis, helicopters and planes. Hidden on foot."),
        Row::toggle("Key panel", KEYS_ON.load(Relaxed))
            .description("Your keys for the vehicle's functions above the speedometer, each lit while it is on."),
        Row::action("Units")
            .detail(if MPH.load(Relaxed) { "mph" } else { "km/h" })
            .description("The speed in km/h or mph. Boats and aircraft show knots too."),
    ];
    for (label, what, _) in FUNCTIONS {
        rows.push(Row::action(label).description(alloc::format!("{what} Tab: change its key.")));
    }
    rows
}

struct SpeedoMenu;

impl MenuHandler for SpeedoMenu {
    fn open(&mut self, _g: &Game<'_>) -> Result<Page> {
        Ok(Page::new(MAIN, "Speedometer", rows()))
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        match event {
            Event::Toggled { page: MAIN, row: ROW_SPEEDO, on } => {
                SPEEDO_ON.store(on, Relaxed);
                g.store().set("speedometer", on)?;
                if !on {
                    zrox::speedo::show(None);
                }
                zrox::log!("speedometer: {}", on_off(on));
            }
            Event::Toggled { page: MAIN, row: ROW_KEYS, on } => {
                KEYS_ON.store(on, Relaxed);
                g.store().set("key_panel", on)?;
                zrox::log!("key panel: {}", on_off(on));
            }
            Event::Selected { page: MAIN, row: ROW_UNITS } => {
                let mph = !MPH.load(Relaxed);
                MPH.store(mph, Relaxed);
                g.store().set("mph", mph)?;
                if let Some(page) = menu.page_mut() {
                    page.set_rows(rows());
                }
                zrox::log!("units: {}", if mph { "mph" } else { "km/h" });
            }
            Event::Selected { page: MAIN, row } if row >= FIRST_FUNCTION => {
                let Some(&(label, _, bit)) = FUNCTIONS.get(row - FIRST_FUNCTION) else { return Ok(()) };
                // No notice: the key panel's icon shows what it is now.
                let on = if bit == functions::ENGINE {
                    let me = g.player()?;
                    let v = me.vehicle()?.ok_or(Error::Refused("you're not in a vehicle"))?;
                    let on = !v.is_engine_on()?;
                    v.set_engine_on(on, true, !on)?;
                    on
                } else {
                    functions::toggle(g, bit)?
                };
                zrox::log!("vehicle function: {label}: {}", on_off(on));
            }
            _ => {}
        }
        Ok(())
    }
}
