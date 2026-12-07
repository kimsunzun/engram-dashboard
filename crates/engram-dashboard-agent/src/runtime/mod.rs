//! The runtime store: the pinned Node.js and the plugin adapters that run on it, installed offline from tarballs the store
//! verified itself (ADR-0469). [`lock`] reads and checks the pins, [`layout`] names the store's folders, [`snapshot`] is
//! the progress the daemon reports. No network and no process here yet.
// ADR-0469

pub mod layout;
pub mod lock;
pub mod snapshot;
