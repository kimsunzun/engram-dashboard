//! The parts of the shell only a phone has. Compiled under `cfg(mobile)` (`lib.rs`); as with `pc`, shared code never names a path into it.
//! - The test build of the PC compiles what stands without the phone's Tauri, so its unit tests run there. The rest ([`run`], [`invokes`],
//!   [`background`]) has the Android build as its check.
// ADR-0551

// Sending the app to the background — a call into the activity.
#[cfg(not(test))]
mod background;
// What those invokes answer, apart from Tauri.
mod answers;
// The invokes a phone answers in its own way.
#[cfg(not(test))]
mod invokes;
// The link of a phone that knows no PC yet.
mod no_link;
// The phone's `run()` — plugins, start-up, the one window, events.
#[cfg(not(test))]
pub(crate) mod run;
// Whether a start settled, and the count of those that did not.
pub(crate) mod starts;
// The window ports of an app with one window.
mod window;
