//! The runtime store: the pinned Node.js and the plugin adapters that run on it, installed offline from tarballs the store
//! verified itself (ADR-0469). [`store`] runs it — a worker that installs and a thread that reports progress —, [`lock`]
//! reads and checks the pins, [`fetch`] downloads and verifies a pinned file, [`unpack`] unpacks the Node.js archive,
//! [`layout`] names the store's folders, [`gc`] removes what no plugin names and empties `.tmp/`, [`snapshot`] is the
//! progress the daemon reports, [`cancel`] stops a job, [`npm`] installs an adapter offline from tarballs [`fetch`]
//! verified, [`demand`] is what the plugins ask it to install, and [`settings`] reads the daemon's `runtime.toml`.
// ADR-0469

pub mod cancel;
pub mod demand;
pub mod fetch;
pub mod gc;
pub mod layout;
pub mod lock;
mod notify;
pub mod npm;
pub mod settings;
pub mod snapshot;
pub mod store;
pub mod unpack;
