//! engram-dashboard-messaging — the inter-agent mail kernel (ADR-0103/0104/0110).
//!
//! ★Role★: the policy "make messages between agents reliably go through while the daemon is alive".
//!
//! ★Complete mutual ignorance (load-bearing — ADR-0110 decision 2)★: this crate **depends on no workspace crate**, and host objects (agent
//!   manager, output sink, control registry) never appear in it; the host (daemon) joins only through the port traits this crate owns
//!   (`service` · `busy`). Feeling the urge to add a workspace dependency means "a port must be dug", not "break the wall".
//!
//! ★Purity invariant (load-bearing — ADR-0104 seam isolation, ADR-0012)★: `mailbox` · `ledger` · `groups` use no tokio or threads
//!   (concurrency is the upper service's), hold no global mutable state, and **never call `Instant::now()`/`SystemTime::now()` in logic**
//!   — time-dependent methods take `now: Instant`, so TTL and timeouts are asserted without real sleeps. `Instant` suffices because the
//!   time is internal, not in the envelope; TTL and reply-by are `Duration` offsets from the injected now.
//!
//! Mail to the user's other PCs: the kernel resolves addresses from the host's `AddressingSources` snapshot and hands remote rows to
//!   `service::RemoteDeliveryPort`; the link, the wire vocabulary and the directory sync are the host's. A PC is only an opaque `NodeRef`
//!   here.
// ADR-0103, ADR-0104, ADR-0110
// ADR-0390, ADR-0391, ADR-0393

pub mod busy;
pub mod envelope;
pub mod groups;
pub mod ledger;
pub mod mailbox;
pub mod service;

/// ★Why not the agent's `AgentId` (load-bearing)★: using it would make this crate depend on a workspace crate and break complete
///   ignorance. The base type is the same `uuid::Uuid`, so the host `AgentId` value passes the boundary
///   unconverted (ADR-0110: ~66 call sites compile unmodified); non-agent participants (external mail service, a person) fit this neutral
///   name too.
pub type PeerId = uuid::Uuid;

/// Deterministic id for tests — the same name always gives the same id, so an agent relaunched under one name reads as "a new incarnation
///   of the same agent" (ADR-0309 — the mail key is the id); same-name entities that must differ
/// do not use this. FNV-1a 128 using only std — the uuid `v5` feature would change the dependency ceiling (ADR-0110).
#[cfg(test)]
pub(crate) fn tid(name: &str) -> PeerId {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let hash = name
        .bytes()
        .fold(OFFSET, |h, b| (h ^ u128::from(b)).wrapping_mul(PRIME));
    PeerId::from_u128(hash)
}

/// ★Why not the daemon's `BoundIdentity`★: that is a control-channel token binding (a product of host authentication) the kernel has no
///   reason to know; it uses only "who sent it and from which generation", and the host converts
///   with a 2-field copy (daemon-side `From<BoundIdentity>`). ★Why epoch is part of identity (load-bearing)★: a re-spawned participant
///   loses context; reply tracking and stale decisions must see epoch so a send from a dead
///   generation is not mistaken for the live one.
/// ★`node` = the PC the sender is on (`None` = this PC)★: a display / routing qualifier only — keys stay agent ids (ids are unique across
///   PCs), so no ledger or mailbox key carries it. The remote entrance fills it from the authenticated link, never from the frame.
// ADR-0393
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SenderIdentity {
    pub peer_id: PeerId,
    pub epoch: u32,
    pub node: Option<NodeRef>,
}

/// ★One PC (daemon) as the kernel sees it — the 32 raw bytes of its node key, opaque★. A fixed-size value, not a `String`, so
///   `SenderIdentity` stays `Copy`; not a uuid alias — the node identity is a key, not an agent id. The ID text format is the host's.
// ADR-0393
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeRef([u8; 32]);

impl NodeRef {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hex of the key — the kernel's own encoding (park payload, logs); not the host's ID text.
    pub(crate) fn to_hex(self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(crate) fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 64 || !s.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(out))
    }
}

impl std::fmt::Debug for NodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NodeRef({})", self.to_hex())
    }
}
