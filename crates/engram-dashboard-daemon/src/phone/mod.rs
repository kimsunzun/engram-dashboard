//! What the daemon's upper layers know about a phone that is linked as a client (ADR-0552, ADR-0553): the admission its link was let in
//!   under, what it may do, what it shows, and the size notice its terminals follow. The link itself — its handshake and its door on the connection
//!   server — is `link::client`.
// ADR-0552, ADR-0553, ADR-0555

pub(crate) mod admission;
pub(crate) mod rights;
pub(crate) mod size_notice;
pub(crate) mod views;

#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod terminal_tests;
#[cfg(test)]
pub(crate) mod tests;
