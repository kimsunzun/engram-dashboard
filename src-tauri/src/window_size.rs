//! The first sizes of the app's windows, picked by name: whoever opens a window names a [`WindowSize`], never numbers. A default a window can leave
//! with a reason. What is drawn inside a page has its own table there.
// ADR-0591

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSize {
    /// One narrow column: an agent's presets, a refused start.
    Narrow,
    /// A window with tabs.
    Normal,
    /// A page with a list at its side (the settings), a graph.
    Large,
}

impl WindowSize {
    /// Logical px at 100 % zoom.
    pub const fn logical(self) -> (f64, f64) {
        match self {
            WindowSize::Narrow => (420.0, 520.0),
            WindowSize::Normal => (720.0, 500.0),
            WindowSize::Large => (970.0, 750.0),
        }
    }
}
