//! What DriveHUD paints, on the processor: the gauge for each kind of vehicle, its key panel and
//! the GPS route's strip (`gauge`), and the small menu (`list`, painted by `gauge::render_menu`).
//! Text by Windows' own GDI (`canvas`). Moved here from vodka's overlay (DriveHUD v1.3.3) as it was.

mod canvas;
pub mod gauge;
pub mod list;

pub use list::{ListKind, ListMenu, ListRow};
