//! The parts of the shell only a phone has. Compiled under `cfg(mobile)` (`lib.rs`); as with `pc`, shared code never names a path into it.
//! A stub: it starts no app. The phone's runner over the phases of `crate::shell` comes with stage 2 of the mobile client (S75).
// ADR-0551

pub(crate) fn run() {
    // Android shows stdout in logcat (tag `RustStdoutStderr`); there is no data folder for a file log yet.
    engram_dashboard_base::logging::init_logging();
    tracing::error!("mobile::run is a stub: the phone app comes with stage 2 (S75)");
}
