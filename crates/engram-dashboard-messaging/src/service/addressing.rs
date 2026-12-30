//! Who the tokens of a send name: groups, ids and names on this PC and on the listed PCs, folded to one row per recipient, and the envelope's `to`.
//! Pure — it reads only the send's one snapshot (the rule = `send.rs` header) and takes no lock. What becomes of a resolved recipient = `send.rs` `admission`,
//! the hint for a duplicate name = `hints.rs` `ambiguous_hint`.
// ADR-0111, ADR-0114, ADR-0116, ADR-0120, ADR-0121, ADR-0309
// ADR-0390, ADR-0391

use super::{AddressingSources, DormantAgent, LiveAgent, PcLink, RemotePc, SendReject};
use crate::groups::{normalize_group_name, GroupError, GroupMember, GroupSource, MemberPools};
use crate::{NodeRef, PeerId, SenderIdentity};

/// ★Which addresses a send may resolve to★ — `All` for this PC's own entrances; `LocalOnly` for mail that came from another PC, so the
///   listed PCs and directory copies are ignored and nothing is forwarded to a third PC (a name not here is `RECIPIENT_NOT_FOUND`).
///   A named argument because `send_pipeline` takes its own snapshot — the caller cannot hand it an emptied one.
// ADR-0390
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveScope {
    All,
    LocalOnly,
}

/// The resolution result for one recipient — resolved only once from the send-time snapshot (ADR-0111 decision 2); re-resolving by name in the decision step would demote an id target to
/// name resolution and diverge within one snapshot.
// ADR-0309
pub(super) enum Resolution {
    Live(LiveAgent),
    /// One asleep profile — parking (spec §5 branch 3, ADR-0116 decision 1).
    Dormant {
        id: PeerId,
        name: String,
    },
    /// The name matched two or more in one layer → `RECIPIENT_AMBIGUOUS`.
    Ambiguous {
        count: usize,
        layer: NameLayer,
    },
    /// Not anywhere → `RECIPIENT_NOT_FOUND` (no parking — ADR-0116 decision 1).
    NotFound,
    /// ★An agent on another PC★ — `name` = what goes to that PC (the token with `@pc` stripped, or the id). `link` decides at admission
    ///   whether it is sent or fails `PEER_OFFLINE`.
    // ADR-0391
    Remote {
        node: NodeRef,
        pc_name: String,
        name: String,
        link: PcLink,
    },
    /// ★Not local, and on two or more PCs★ (a bare name in 2+ copies, or an id listed by 2+ copies) → `RECIPIENT_AMBIGUOUS` with the
    ///   `name@pc` candidates, sorted.
    // ADR-0391
    RemoteAmbiguous {
        candidates: Vec<String>,
    },
}

/// The layer where the duplicate name was caught — the hint's count and label must point at the same layer (`ambiguous_hint`).
#[derive(Debug, Clone, Copy)]
pub(super) enum NameLayer {
    Live,
    Saved,
}

impl NameLayer {
    pub(super) fn label(self) -> &'static str {
        match self {
            NameLayer::Live => "live",
            NameLayer::Saved => "saved",
        }
    }
}

pub(super) struct ResolvedRecipient {
    /// The notation as the sender wrote it, for the response row (trimmed only, ADR-0101); an `@` expansion result is the registry name.
    pub(super) display: String,
    pub(super) to: Resolution,
}

impl ResolvedRecipient {
    /// The receiving id — session id if alive, profile id if asleep. `None` if unresolved or on another PC (its id comes with the verdict).
    pub(super) fn id(&self) -> Option<PeerId> {
        match &self.to {
            Resolution::Live(a) => Some(a.id),
            Resolution::Dormant { id, .. } => Some(*id),
            Resolution::Ambiguous { .. }
            | Resolution::NotFound
            | Resolution::Remote { .. }
            | Resolution::RemoteAmbiguous { .. } => None,
        }
    }

    /// The name for the ledger row, parked item and envelope `to` — the registry name if resolved locally (kept even when targeted by id), else the notation.
    pub(super) fn name(&self) -> &str {
        match &self.to {
            Resolution::Live(a) => &a.name,
            Resolution::Dormant { name, .. } => name,
            Resolution::Ambiguous { .. }
            | Resolution::NotFound
            | Resolution::Remote { .. }
            | Resolution::RemoteAmbiguous { .. } => &self.display,
        }
    }

    /// Is it the same row — the same id if resolved, the same (PC, stripped token) if remote (ADR-0393: one row per PC and token), the same notation if
    ///   unresolved (`push_recipient`).
    fn same_row(&self, other: &ResolvedRecipient) -> bool {
        match (&self.to, &other.to) {
            (
                Resolution::Remote {
                    node: a, name: an, ..
                },
                Resolution::Remote {
                    node: b, name: bn, ..
                },
            ) => a == b && an == bn,
            (Resolution::Remote { .. }, _) | (_, Resolution::Remote { .. }) => false,
            _ => match (self.id(), other.id()) {
                (Some(a), Some(b)) => a == b,
                (None, None) => self.display == other.display,
                _ => false,
            },
        }
    }
}

/// One input token (input order preserved) — the order axis of envelope `to` assembly and the source of the rows it contributed (a slot in `Addressing.recipients`).
/// ★Why it holds "the rows it contributed" (A5 regression, load-bearing)★: deciding `to` inclusion by "did the token create a row after dedup" drops `@all` wholesale when earlier explicit targets absorb
/// its whole expansion (`["bob","carol","@all"]` → `to="bob,carol"`). spec §1: the value lists the tokens the sender wrote and only **failed** tokens drop; absorption is not failure. So each token records
/// all rows it resolved, and inclusion = any of them was decided accepted.
pub(super) enum AddressToken {
    Name { row: usize },
    Group { label: String, rows: Vec<usize> },
}

pub(super) struct Addressing {
    pub(super) recipients: Vec<ResolvedRecipient>,
    pub(super) tokens: Vec<AddressToken>,
}

/// ★Recipient resolution (spec §5 order; pure — looks only at the entrance snapshot)★. Order: ① trim (comma splitting is CLI-entrance only) → ② expand `@` elements (excluding the sender) →
/// ③ join with names → ④ resolve per element (expanded ones are already ids) → ⑤ dedup (fold key = resolved id, or the notation if unresolved; one recipient = one delivery = one row). The 3-branch
/// decision is the caller's (`admission`).
/// ★Row order is deterministic (pinned by tests — spec §5)★: explicit tokens in written order, then `@`expansion results in name lexicographic order; dedup keeps the first appearance (explicit
/// precede expansion, so an overlapping recipient's position follows its explicit one).
/// ★`@`address error = whole send-level bounce (ADR-0114 decision 3)★: `@name` other than `@all` / `@here` or a rule violation → `GROUP_NOT_FOUND`; an empty final set → `GROUP_EMPTY` (judged on
/// expansion ∪ explicit, not per element).
/// ★Sender exclusion in expansion (spec §4 — the spec is canonical, ADR-0111 decision 4 has no such wording)★: omit it and the sender receives its own broadcast. A direct-target self-send is delivered
/// (exclusion applies only to expansion), so `["@all", "<own-name>"]` sends 1 row to oneself.
// ADR-0111, ADR-0114, ADR-0121
pub(super) fn resolve_addressing(
    groups: &dyn GroupSource,
    to: &[String],
    from: SenderIdentity,
    sources: &AddressingSources,
    scope: ResolveScope,
) -> Result<Addressing, SendReject> {
    // ★Which vocabulary reads which pool is decided by the source (`groups::MemberPools`)★ — here only build the pool and remove the sender (ADR-0121 decision 1).
    // ★The sender is removed by id only (ADR-0309, TRD S29 §4 X3)★: by name would also drop another agent sharing the name (live twin, asleep profile), and an asleep same-name could
    //   otherwise resolve to the sender's own live session and receive its broadcast.
    // ★A live session with no turn signal enters the live pool★ (roster has no capability condition — ADR-0116 decision 7); its mail waits only while its program starts (ADR-0590).
    let live_pool: Vec<GroupMember> = sources
        .roster
        .iter()
        .filter(|a| a.id != from.peer_id)
        .map(|a| GroupMember {
            id: a.id,
            name: a.name.clone(),
        })
        .collect();
    let dormant_pool: Vec<GroupMember> = sources
        .dormant
        .iter()
        .filter(|d| d.id != from.peer_id)
        .map(|d| GroupMember {
            id: d.id,
            name: d.name.clone(),
        })
        .collect();
    let pools = MemberPools {
        live: &live_pool,
        dormant: &dormant_pool,
    };

    let mut tokens: Vec<AddressToken> = Vec::with_capacity(to.len());
    let mut recipients: Vec<ResolvedRecipient> = Vec::new();
    let mut expanded: Vec<(usize, GroupMember)> = Vec::new();

    for (i, raw) in to.iter().enumerate() {
        let token = raw.trim();
        if token.starts_with('@') {
            let norm = normalize_group_name(token).map_err(|e| group_reject(e, token))?;
            let members = groups
                .resolve(&norm, pools)
                .map_err(|e| group_reject(e, token))?;
            for m in members {
                expanded.push((i, m));
            }
            tokens.push(AddressToken::Group {
                label: norm,
                rows: Vec::new(),
            });
        } else {
            let row = push_recipient(
                &mut recipients,
                ResolvedRecipient {
                    display: token.to_string(),
                    to: resolve_token(token, sources, scope),
                },
            );
            tokens.push(AddressToken::Name { row });
        }
    }
    expanded.sort_by(|a, b| a.1.name.cmp(&b.1.name).then(a.0.cmp(&b.0)));
    for (i, member) in expanded {
        // ★Expanded members resolve directly by id (ADR-0309 decision 3)★ — by name would fold same-name twins into one `RECIPIENT_AMBIGUOUS` row (TRD S29 §4 X1). An id not in the pool is a
        //   source defect, surfaced as not found.
        let to = resolve_id(member.id, sources).unwrap_or(Resolution::NotFound);
        let row = push_recipient(
            &mut recipients,
            ResolvedRecipient {
                display: member.name,
                to,
            },
        );
        if let AddressToken::Group { rows, .. } = &mut tokens[i] {
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
    }

    if recipients.is_empty() {
        // Unreachable with any explicit target (a name token makes a row even if resolution fails) — so only "all tokens were `@`addresses expanding to 0 people" (e.g. `["@all"]`, sender alone).
        return Err(SendReject::GroupEmpty);
    }
    Ok(Addressing { recipients, tokens })
}

/// ★One token → the recipient (spec §5)★ — the **same rule** as the control entrance's `resolve_in` (agent crate).
/// ① If it reads as a UUID (`PeerId::parse_str` — uppercase, braces, no hyphens, `urn:uuid:`) look it up as live id → asleep id, else fall through to the name. Id first so a UUID-shaped **name**
///    cannot hijack someone else's id target.
/// ② Name (exact, case-sensitive, no prefix): live 1 = live · live 2+ = ambiguous (live) · live 0 and asleep 1 = asleep · asleep 2+ = ambiguous (stored) · 0 = not found. ★A hit in the live layer
///    means the asleep layer is not looked at (spec §5 branch order)★ — "1 live + 1 asleep same name → the live one".
/// ★If the two entrances diverge, the agent that got the letter and the one the control command reached differ★ — guarded by the daemon crate's `tests/control_agent.rs` `resolver_alignment`,
///   which runs this function through `handle_send`. Domains differ: control sees live and asleep as one registry, mail has live beat asleep.
/// ★Across PCs (`ResolveScope::All` only — ADR-0391 decision 1)★: ⓪ before everything, `name@pc` (the text after the last `@` is a listed PC name,
///   ignoring case) goes to that PC without consulting its copy — it wins over a local agent literally named the whole token; then ①② as above —
///   anything found here ends here (a local agent always wins); ③ a UUID-shaped token listed by a copy → that PC (2+ copies → ambiguous);
///   ④ a bare name in the copies (connected or not, live or asleep) counted per PC: one → that PC, 2+ → ambiguous with `name@pc` candidates; a PC
///   whose directory is unknown this run is not counted. Whether the chosen PC is reachable is admission's (`PEER_OFFLINE`).
// ADR-0116, ADR-0120, ADR-0309, ADR-0391
pub(super) fn resolve_token(
    token: &str,
    sources: &AddressingSources,
    scope: ResolveScope,
) -> Resolution {
    let remote = scope == ResolveScope::All;
    if remote {
        if let Some(found) = resolve_at_pc(token, sources) {
            return found;
        }
    }
    let as_id = PeerId::parse_str(token).ok();
    if let Some(found) = as_id.and_then(|id| resolve_id(id, sources)) {
        return found;
    }
    let local = resolve_local_name(token, sources);
    if !remote || !matches!(local, Resolution::NotFound) {
        return local;
    }
    if let Some(found) = as_id.and_then(|id| resolve_remote_id(id, token, sources)) {
        return found;
    }
    resolve_remote_name(token, sources)
}

/// Step ⓪ of `resolve_token` — `name@pc`. `None` = the text after the last `@` names no listed PC (the token is then an ordinary name).
// ADR-0391
fn resolve_at_pc(token: &str, sources: &AddressingSources) -> Option<Resolution> {
    let (name, pc) = token.rsplit_once('@')?;
    let pc = pc.to_lowercase();
    let target = sources.pcs.iter().find(|p| p.name.to_lowercase() == pc)?;
    Some(remote_to(target, name))
}

/// Step ③ — an id no local agent has, looked up in the known copies.
// ADR-0391
fn resolve_remote_id(id: PeerId, token: &str, sources: &AddressingSources) -> Option<Resolution> {
    let hits: Vec<(&RemotePc, &str)> = sources
        .pcs
        .iter()
        .filter_map(|pc| {
            let entry = pc.directory.as_ref()?.iter().find(|e| e.id == id)?;
            Some((pc, entry.name.as_str()))
        })
        .collect();
    match hits.as_slice() {
        [] => None,
        [(pc, _)] => Some(remote_to(pc, token)),
        many => Some(Resolution::RemoteAmbiguous {
            candidates: sorted_candidates(many.iter().map(|(pc, name)| (*name, *pc))),
        }),
    }
}

/// Step ④ — a bare name, exact and case-sensitive, counted per PC over the known copies only (ADR-0391 decision 1-4).
// ADR-0391
fn resolve_remote_name(token: &str, sources: &AddressingSources) -> Resolution {
    let hits: Vec<&RemotePc> = sources
        .pcs
        .iter()
        .filter(|pc| {
            pc.directory
                .as_ref()
                .is_some_and(|d| d.iter().any(|e| e.name == token))
        })
        .collect();
    match hits.as_slice() {
        [] => Resolution::NotFound,
        [pc] => remote_to(pc, token),
        many => Resolution::RemoteAmbiguous {
            candidates: sorted_candidates(many.iter().map(|pc| (token, *pc))),
        },
    }
}

fn remote_to(pc: &RemotePc, name: &str) -> Resolution {
    Resolution::Remote {
        node: pc.node,
        pc_name: pc.name.clone(),
        name: name.to_string(),
        link: pc.link,
    }
}

fn sorted_candidates<'a>(hits: impl Iterator<Item = (&'a str, &'a RemotePc)>) -> Vec<String> {
    let mut out: Vec<String> = hits
        .map(|(name, pc)| format!("{name}@{}", pc.name))
        .collect();
    out.sort();
    out
}

/// The listed PCs whose directory is unknown this run — named in the not-found hint (they were not searched).
// ADR-0391
pub(super) fn unknown_directory_pcs(pcs: &[RemotePc]) -> Vec<String> {
    pcs.iter()
        .filter(|p| p.directory.is_none())
        .map(|p| p.name.clone())
        .collect()
}

/// Step ② of `resolve_token` — the local name rule, unchanged by the remote branch.
fn resolve_local_name(token: &str, sources: &AddressingSources) -> Resolution {
    let live: Vec<&LiveAgent> = sources.roster.iter().filter(|a| a.name == token).collect();
    match live.as_slice() {
        [] => {}
        [only] => return Resolution::Live((*only).clone()),
        many => {
            return Resolution::Ambiguous {
                count: many.len(),
                layer: NameLayer::Live,
            }
        }
    }
    let dormant: Vec<&DormantAgent> = sources.dormant.iter().filter(|d| d.name == token).collect();
    match dormant.as_slice() {
        [] => Resolution::NotFound,
        [only] => Resolution::Dormant {
            id: only.id,
            name: only.name.clone(),
        },
        many => Resolution::Ambiguous {
            count: many.len(),
            layer: NameLayer::Saved,
        },
    }
}

/// One registry id → the recipient. `None` if neither live nor asleep.
fn resolve_id(id: PeerId, sources: &AddressingSources) -> Option<Resolution> {
    if let Some(a) = sources.roster.iter().find(|a| a.id == id) {
        return Some(Resolution::Live(a.clone()));
    }
    sources
        .dormant
        .iter()
        .find(|d| d.id == id)
        .map(|d| Resolution::Dormant {
            id: d.id,
            name: d.name.clone(),
        })
}

/// Puts one recipient into the row list and returns that row's position (the existing one if already there). ★Dedup keeps the first appearance (spec §5)★: an overlapping recipient's row position and
/// notation follow the first-written token (response `to` = WYSIWYA). ★Same row = same id if resolved, same notation if unresolved (ADR-0309)★: one agent by overlapping name/id/`@all` is one row,
/// same-name twins targeted each by id are two rows (TRD S29 §4 X2). ★Do not fold by name★ — a twin would vanish without a row (violates spec §6 "one recipient = 1 row"). An unresolved notation
/// does not mix with resolved rows: `["dup", "<dup1 id>"]` = a name row `RECIPIENT_AMBIGUOUS` + an id row delivered.
fn push_recipient(recipients: &mut Vec<ResolvedRecipient>, candidate: ResolvedRecipient) -> usize {
    if let Some(pos) = recipients.iter().position(|r| r.same_row(&candidate)) {
        return pos;
    }
    recipients.push(candidate);
    recipients.len() - 1
}

/// An `@`address resolution error → send-level bounce. A rule violation also folds into "no such address" (fits the sender; no new code outside the spec §6 vocabulary — the entrance hint says how to fix).
fn group_reject(e: GroupError, raw: &str) -> SendReject {
    match e {
        GroupError::NotFound { name } => SendReject::GroupNotFound { name },
        GroupError::InvalidName { .. } => SendReject::GroupNotFound {
            name: raw.to_string(),
        },
    }
}

/// ★Envelope `to` assembly (spec §1 — freeze target)★: accepted explicit targets by canonical name, `@`addresses kept as the token (not expanded), failed tokens excluded, in input order (`"@all,carol"`).
/// ★Inclusion = the token's resolved recipients are not all failures (A5 regression, load-bearing)★: not "did it create a row" — a token absorbed by dedup (`@all` in `["bob","carol","@all"]`) makes
/// no row but is not a failure either (spec §1: only failed tokens drop). ★Written once (M4)★: `["bob","bob"]` or name+id of one agent must not give `to="bob,bob"` (false headcount to the
/// receiving LLM); keep the first, fold later duplicates, compared by value (same-name twins accepted → name once). ★Expanded list not carried instead★ — disclosing recipients/roles (cc) is v2 (spec §8).
pub(super) fn build_to_attr(addr: &Addressing, admitted: &[bool]) -> String {
    // The index of `admitted` matches the `recipients` order.
    let mut parts: Vec<String> = Vec::new();
    for token in &addr.tokens {
        match token {
            AddressToken::Name { row } => {
                let name = addr.recipients[*row].name();
                if admitted[*row] && !parts.iter().any(|p| p == name) {
                    parts.push(name.to_string());
                }
            }
            AddressToken::Group { label, rows } => {
                if rows.iter().any(|r| admitted[*r]) && !parts.iter().any(|p| p == label) {
                    parts.push(label.clone());
                }
            }
        }
    }
    parts.join(",")
}

pub(super) fn live_names_hint(roster: &[LiveAgent]) -> String {
    if roster.is_empty() {
        return "(none)".to_string();
    }
    roster
        .iter()
        .map(|a| a.name.clone())
        .collect::<Vec<_>>()
        .join(", ")
}
