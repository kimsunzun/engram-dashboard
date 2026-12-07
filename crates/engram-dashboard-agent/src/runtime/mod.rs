//! The runtime store: the pinned Node.js and the plugin adapters that run on it, installed offline from tarballs the store
//! verified itself (ADR-0469). [`lock`] reads and checks the pins, [`fetch`] downloads and verifies a pinned file,
//! [`unpack`] unpacks the Node.js archive, [`layout`] names the store's folders, [`snapshot`] is the progress the daemon
//! reports, [`cancel`] stops a job, and [`npm`] installs an adapter offline from tarballs [`fetch`] verified.
// ADR-0469

pub mod cancel;
pub mod fetch;
pub mod layout;
pub mod lock;
pub mod npm;
pub mod snapshot;
pub mod unpack;
