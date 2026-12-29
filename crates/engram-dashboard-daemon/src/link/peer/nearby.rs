//! Nearby Engram PCs on the same network — what this PC's mDNS reported, for `peer.list` ("PCs nearby") and the names shown beside
//!   IDs that knocked. ★Pure★: time comes in as an argument; the runtime feeds it the link adapter's LAN events of the running endpoint
//!   and clears it when that endpoint goes or Local network is switched off. Memory only.
//!
//! ★Nothing in it is authenticated★ — any host on the LAN can announce any ID, name and addresses. Names are made visible and capped
//!   here (`approvals::text::visible`, [`MAX_LAN_NAME_BYTES`]) and are shown as text only, always beside the ID. Bounded: at most
//!   [`MAX_NEARBY`] rows (the one heard from least recently goes first) and [`MAX_NEARBY_ADDRS`] addresses per row, so a host
//!   announcing rotating keys or long address lists cannot grow it. This PC and listed PCs are filtered when it is read, not when it is
//!   fed — a PC removed from the list shows here at once if it has a row. A listed PC may have none, because it is dialed: the runtime asks the
//!   LAN for its record when it is removed (`Actor::revoke`).

// ADR-0465

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Instant, SystemTime};

use unicode_segmentation::UnicodeSegmentation;

use super::approvals::text::visible;
use super::gate::MAX_KNOCKS;
use super::id::PeerId;
use super::trusted::MAX_LAN_NAME_BYTES;

/// Rows kept — the knock list's bound.
pub(crate) const MAX_NEARBY: usize = MAX_KNOCKS;
/// Addresses kept per row (the first ones announced).
pub(crate) const MAX_NEARBY_ADDRS: usize = 8;

/// One nearby PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NearbyPc {
    pub(crate) id: PeerId,
    /// The name it announces, made visible and capped — `None` = it announces none.
    pub(crate) name: Option<String>,
    pub(crate) addrs: Vec<SocketAddr>,
    pub(crate) last_seen: SystemTime,
}

#[derive(Debug)]
struct Entry {
    pc: NearbyPc,
    last: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct Nearby {
    by_id: HashMap<PeerId, Entry>,
}

impl Nearby {
    /// A PC announced itself or its record changed.
    pub(crate) fn seen(
        &mut self,
        id: PeerId,
        name: Option<&str>,
        addrs: &[SocketAddr],
        now: Instant,
        wall: SystemTime,
    ) {
        let pc = NearbyPc {
            id,
            name: name.map(shown_name).filter(|name| !name.is_empty()),
            addrs: addrs.iter().take(MAX_NEARBY_ADDRS).copied().collect(),
            last_seen: wall,
        };
        if !self.by_id.contains_key(&id) && self.by_id.len() >= MAX_NEARBY {
            let oldest = self
                .by_id
                .iter()
                .min_by_key(|(_, e)| e.last)
                .map(|(id, _)| *id);
            if let Some(oldest) = oldest {
                self.by_id.remove(&oldest);
            }
        }
        self.by_id.insert(id, Entry { pc, last: now });
    }

    /// Its record expired. Returns whether a row went.
    pub(crate) fn gone(&mut self, id: &PeerId) -> bool {
        self.by_id.remove(id).is_some()
    }

    /// Everything goes (the endpoint went, or Local network was switched off). Returns whether anything went.
    pub(crate) fn clear(&mut self) -> bool {
        let had = !self.by_id.is_empty();
        self.by_id.clear();
        had
    }

    /// The rows, most recently heard first, without `hidden` ones (this PC, the listed PCs).
    pub(crate) fn list(&self, hidden: impl Fn(&PeerId) -> bool) -> Vec<NearbyPc> {
        let mut entries: Vec<&Entry> = self.by_id.values().filter(|e| !hidden(&e.pc.id)).collect();
        entries.sort_by(|a, b| b.last.cmp(&a.last));
        entries.into_iter().map(|e| e.pc.clone()).collect()
    }
}

/// A name from the network as it is shown: one line, every control and invisible character visible, at most [`MAX_LAN_NAME_BYTES`].
///   Built one user-perceived character at a time from its visible form, so a cut never splits an escape (`\"`) or a replacement
///   character, and a cut name ends with `…` (room for it is kept).
fn shown_name(raw: &str) -> String {
    const MORE: char = '…';
    let whole = visible(raw, usize::MAX);
    if whole.len() <= MAX_LAN_NAME_BYTES {
        return whole;
    }
    let mut out = String::new();
    for cluster in raw.graphemes(true) {
        let piece = visible(cluster, 1);
        if out.len() + piece.len() > MAX_LAN_NAME_BYTES - MORE.len_utf8() {
            break;
        }
        out.push_str(&piece);
    }
    out.push(MORE);
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn id(n: u8) -> PeerId {
        PeerId::from_bytes([n; 32])
    }

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([192, 168, 0, 7], port))
    }

    #[test]
    fn a_seen_pc_is_listed_and_a_gone_one_leaves() {
        let mut nearby = Nearby::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        nearby.seen(id(1), Some("home"), &[addr(1)], t, wall);
        nearby.seen(id(2), None, &[], t + Duration::from_secs(1), wall);
        let list = nearby.list(|_| false);
        assert_eq!(
            list.iter().map(|pc| pc.id).collect::<Vec<_>>(),
            [id(2), id(1)],
            "most recent first"
        );
        assert_eq!(list[1].name.as_deref(), Some("home"));
        assert_eq!(list[1].addrs, [addr(1)]);
        assert_eq!(list[0].name, None);
        assert!(nearby.gone(&id(1)));
        assert!(!nearby.gone(&id(1)));
        assert_eq!(nearby.list(|_| false).len(), 1);
        assert!(nearby.clear());
        assert!(!nearby.clear());
        assert!(nearby.list(|_| false).is_empty());
    }

    #[test]
    fn a_changed_record_replaces_the_row() {
        let mut nearby = Nearby::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        nearby.seen(id(1), Some("home"), &[addr(1)], t, wall);
        nearby.seen(
            id(1),
            Some("office"),
            &[addr(2)],
            t + Duration::from_secs(1),
            wall,
        );
        let list = nearby.list(|_| false);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name.as_deref(), Some("office"));
        assert_eq!(list[0].addrs, [addr(2)]);
    }

    #[test]
    fn hidden_pcs_are_left_out_when_read() {
        let mut nearby = Nearby::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        nearby.seen(id(1), Some("me"), &[], t, wall);
        nearby.seen(id(2), Some("listed"), &[], t, wall);
        nearby.seen(id(3), Some("stranger"), &[], t, wall);
        let list = nearby.list(|pc| *pc == id(1) || *pc == id(2));
        assert_eq!(list.iter().map(|pc| pc.id).collect::<Vec<_>>(), [id(3)]);
        assert_eq!(
            nearby.list(|_| false).len(),
            3,
            "kept — shown again once no longer listed"
        );
    }

    #[test]
    fn rows_and_addresses_per_row_stay_bounded() {
        let mut nearby = Nearby::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        let many: Vec<SocketAddr> = (1..=40).map(addr).collect();
        for n in 0..=MAX_NEARBY as u8 {
            nearby.seen(
                id(n),
                None,
                &many,
                t + Duration::from_secs(u64::from(n)),
                wall,
            );
        }
        let list = nearby.list(|_| false);
        assert_eq!(list.len(), MAX_NEARBY);
        assert!(
            !list.iter().any(|pc| pc.id == id(0)),
            "the least recent went"
        );
        assert!(list.iter().all(|pc| pc.addrs.len() == MAX_NEARBY_ADDRS));
    }

    #[test]
    fn an_announced_name_is_made_visible_and_capped() {
        let mut nearby = Nearby::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        nearby.seen(id(1), Some("ho\u{202E}me\nx"), &[], t, wall);
        nearby.seen(id(2), Some(&"\u{C0AC}".repeat(40)), &[], t, wall);
        nearby.seen(id(3), Some(""), &[], t, wall);
        let list = nearby.list(|_| false);
        let name = |n: u8| list.iter().find(|pc| pc.id == id(n)).unwrap().name.clone();
        assert_eq!(name(1).as_deref(), Some("ho\u{FFFD}me\u{FFFD}x"));
        // 40 × 3 bytes: 20 characters and the cut mark fit in 63 bytes.
        let long = name(2).unwrap();
        assert_eq!(long, format!("{}…", "\u{C0AC}".repeat(20)));
        assert!(long.len() <= MAX_LAN_NAME_BYTES);
        assert_eq!(name(3), None, "an empty name is none");
    }

    #[test]
    fn a_cut_never_splits_an_escape_and_ends_with_the_cut_mark() {
        // Each quote shows as two bytes (`\"`); an odd byte budget would split one if cut after escaping.
        let shown = shown_name(&format!("a{}", "\"".repeat(40)));
        assert!(shown.len() <= MAX_LAN_NAME_BYTES, "{shown:?}");
        assert!(shown.ends_with('…'), "{shown:?}");
        let body = shown.trim_end_matches('…');
        assert_eq!(
            body,
            format!("a{}", "\\\"".repeat(29)),
            "whole escapes only"
        );
        // A name that fits is shown whole, with no mark.
        assert_eq!(
            shown_name(&"n".repeat(MAX_LAN_NAME_BYTES)),
            "n".repeat(MAX_LAN_NAME_BYTES)
        );
    }
}
