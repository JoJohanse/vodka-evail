//! The mod's small menu as it stands: its rows come from the mod inside the title, `gauge.rs`
//! draws them ([`super::gauge::render_menu`]).

/// What a row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Action,
    Submenu,
    Toggle(bool),
}

/// One row: its label, a detail shown on the right (what it is set to), what it does, the key
/// bound to it (empty: none) and the key panel's icon for a vehicle function's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    pub label: String,
    pub detail: String,
    pub kind: ListKind,
    pub key: String,
    pub icon: String,
}

/// The menu as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListMenu {
    /// Small, at the right of the title.
    pub brand: String,
    pub title: String,
    /// The rows shown (at most [`ROWS`]).
    pub rows: Vec<ListRow>,
    pub highlighted: Option<usize>,
    /// The index of the first row shown among all the page's, and how many it has.
    pub first: usize,
    pub total: usize,
    pub description: String,
    /// A line in amber (asking for a key, a key refused).
    pub note: String,
    /// The menu's own keys at the bottom, as keycaps and what each does.
    pub keys: Vec<(String, String)>,
}

/// Rows a page shows at once (the mod's own count).
pub const ROWS: usize = 10;
