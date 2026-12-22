//! The fake ACP agent for this crate's tests: the agent package's `src/bin/fake_acp/`, compiled as this package's own bin.
//!   The script format is in that `main.rs` head.
// ADR-0475
// `clippy --all-targets` compiles a bin in test mode even with `test = false`, and the `acp/` files this bin includes carry
//   the lib's unit tests, which need the lib's test helpers — so in test mode the bin is empty.
#![cfg(not(test))]

#[path = "../../../engram-dashboard-agent/src/bin/fake_acp/acp.rs"]
mod acp;
#[path = "../../../engram-dashboard-agent/src/bin/fake_acp/fake.rs"]
mod fake;

fn main() -> std::process::ExitCode {
    fake::main()
}
