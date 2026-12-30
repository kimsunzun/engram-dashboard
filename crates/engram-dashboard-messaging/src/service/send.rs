//! The send: `handle_send`, the pipeline behind it and behind the remote entrance (`remote.rs`), the decision per recipient, and the close of the
//! contract a reply answers. Who a token names = `addressing.rs`, the item on the queue = `parking.rs`, its injection = `drain.rs`, the contract a request
//! opens = `contracts.rs`, the outcome of a remote row = `remote.rs`, the hint texts = `hints.rs`,
//! the close of the contracts a deleted profile leaves = `notices.rs` `handle_profile_deleted`.
//! The single lock, what may run under it, and the ordering guarantee = `service.rs` header: the pipeline decides, records and enqueues in one lock span
//! and hands over remote mail, drains and logs after it.
//!
//! ★Per-recipient decision (spec §5, ADR-0116 decision 1)★ looks at the identity axis only; "can they receive now" is the drain's job. Rule:
//! send if alive, wait if it may come alive later, fail loudly if it does not exist.
//!   1. Entrance bounce → per-recipient failure row: in neither roster nor profiles → `RECIPIENT_NOT_FOUND`; a duplicated name in any layer →
//!      `RECIPIENT_AMBIGUOUS` (for a name spanning alive and asleep the alive side wins).
//!   2. Alive — enqueue, then the same-call drain decides the outcome. Capability only decides "when to put it in" (ADR-0116 decision 7).
//!   3. Asleep (profile exists, not in the roster) — enqueue, ring once and mark `pending`; it waits for the re-appearance flush. There is no wake (spec §8 v2).
//! Mailbox overflow in any branch is `failed` + `MAILBOX_FULL` for that recipient only (spec §5 partial progress).
//!
//! ★One decision-source snapshot per send (ADR-0111 decision 2, ADR-0116)★: one `addressing_sources` call (sessions + profile list + the listed PCs); re-taking it
//! per recipient would bring back half-decisions. The profile-list race is bounded and accepted (spec §5); TTL and delete cleanup collect the residue.
// ADR-0111, ADR-0114, ADR-0116, ADR-0118, ADR-0125
// ADR-0390, ADR-0391, ADR-0393

use std::time::Instant;

use super::addressing::{
    build_to_attr, live_names_hint, resolve_addressing, unknown_directory_pcs, AddressToken,
    Resolution, ResolvedRecipient,
};
use super::contracts::{
    log_contract_retirements, open_reservation, PendingContract, RetirementLog,
};
use super::hints::{
    ambiguous_hint, awaiting_hint, cross_pc_ambiguous_hint, mailbox_full_hint, name_too_long_hint,
    park_hint_dormant, peer_offline_hint, pending_hint, remote_meta_hint, remote_rows_hint,
    remote_token_too_long_hint,
};
use super::parking::{park_into, ParkRequest, ParkSideEffects};
use super::remote::{log_remote_capped, validate_inbound_contract};
use super::{
    remote_name_ok, AddressingSources, FailCode, MessagingService, MessagingState, OutboundMail,
    OutboundRow, PcLink, RecipientResult, ResolveScope, SendMeta, SendReject, SendStatus,
    MAX_REMOTE_ROWS, REMOTE_NAME_MAX_BYTES,
};
use crate::envelope::Entrance;
use crate::ledger::{DeliveryStatus, OpenOutcome, RemoteSend, ReplyFailOutcome, ReplyOutcome};
use crate::mailbox::{ParkError, ParkKind};
use crate::{NodeRef, PeerId, SenderIdentity};

impl MessagingService {
    /// The only send function the entrance (ingress) calls after argument validation and auth.
    ///   - `msg_id`: logical message id from the upper layer (ledger correlation, response `id`).
    ///   - `from`: token-derived sender identity (ADR-0086); used for observation and `@all` sender exclusion.
    ///   - `sender_name`: the envelope sender name, already canonical (ADR-0101).
    ///   - `to`: recipient tokens (agent name, exact PeerId string, or `@`address, mixable). Comma splitting is CLI-entrance only and done before here (MCP elements
    ///     never split — spec §6). Non-empty (an empty list is bounced as `INVALID_SEND_ARGS`).
    ///   - `body`: the unwrapped body.
    /// ★Return★: N per-recipient rows (spec §6) or a send-level bounce (`SendReject` — only address-space errors and id collisions; zero side effects). Even if every
    /// recipient fails it is `Ok(all rows failed)` (spec §5 partial progress). `delivered` if the drain actually injected the letter, else `pending` (spec §6).
    /// ★Two passes (load-bearing)★: parking stores envelope materials but `to` is unknown until every recipient is decided; one pass would fix an incomplete `to` into the
    /// first parked item. Per-recipient branches: module header.
    /// ★Reply contract (spec §3, ADR-0111 decision 5)★: with `meta.request`, a contract opens for each accepted recipient (key `(msg_id, recipient id)`; asleep uses its profile
    /// id, ADR-0309) **before enqueue** — deferring would deliver an untracked request (spec §3 item 5). With `meta.reply_to`, the contract is closed by strict replier match
    /// once accepted (delivery unaffected if that fails).
    /// ★Remote rows (ADR-0393)★: a row for an agent on another PC comes back `pending` with an "awaiting" hint; the entrance then calls
    ///   `await_remote_answer` to replace it with the outcome or "unconfirmed". This entrance resolves with `ResolveScope::All` and is for this
    /// PC's own agents only — never `Entrance::Remote` (mail from another PC goes through `handle_remote_mail`).
    // ADR-0111, ADR-0114, ADR-0125
    #[allow(clippy::too_many_arguments)]
    pub fn handle_send(
        &self,
        msg_id: &str,
        from: SenderIdentity,
        sender_name: &str,
        to: &[String],
        body: &str,
        entrance: Entrance,
        meta: &SendMeta,
    ) -> Result<Vec<RecipientResult>, SendReject> {
        debug_assert!(
            entrance != Entrance::Remote,
            "mail from another PC enters only through handle_remote_mail (validation, backstop, local-only resolution — ADR-0390)"
        );
        self.send_pipeline(
            msg_id,
            from,
            sender_name,
            to,
            body,
            entrance,
            meta,
            ResolveScope::All,
        )
        .map(|o| o.results)
    }

    /// The send pipeline behind `handle_send` and the remote entrance — `scope` is the only difference (no forwarding, ADR-0390).
    // ADR-0111, ADR-0114, ADR-0125, ADR-0390, ADR-0393
    #[allow(clippy::too_many_arguments)]
    pub(super) fn send_pipeline(
        &self,
        msg_id: &str,
        from: SenderIdentity,
        sender_name: &str,
        to: &[String],
        body: &str,
        entrance: Entrance,
        meta: &SendMeta,
        scope: ResolveScope,
    ) -> Result<SendOutcome, SendReject> {
        // ★Ingress is the only validator★: this function and `SendMeta` are pub, so another assembly could pass request+reply_to together (opens one contract while closing
        //   another's). Local validation is not duplicated so bounce wording does not diverge per entrance; a debug build blows up wiring mistakes
        //   instead. Mail from another PC is the exception: `validate_inbound` re-checks the pure contract rules before it gets here.
        debug_assert!(
            !(meta.request && meta.reply_to.is_some()),
            "ingress is the only validator — request and reply_to are mutually exclusive (spec §6)"
        );
        debug_assert_eq!(
            meta.reply_by.is_some(),
            meta.reply_by_raw.is_some(),
            "reply_by carries the parsed value and the original notation as a pair (SendMeta)"
        );
        debug_assert!(
            meta.to_attr.is_none(),
            "the envelope to is fixed once by handle_send after the acceptance decision of every recipient (spec §1)"
        );
        debug_assert!(
            !to.is_empty(),
            "an empty recipient list is bounced by the entrance with INVALID_SEND_ARGS (spec §6)"
        );

        // 1) One decision-source snapshot (outside the lock).
        let sources = self.port.addressing_sources();
        let mut closing = ReplyClosing {
            in_reply_to: meta.reply_to.as_deref(),
            replier_id: from.peer_id,
            done: None,
        };

        // 2) Address resolution (pure).
        let addressing = resolve_addressing(&self.groups, to, from, &sources, scope)?;
        // Delivery records this send leaves = recipient count including failure rows (spec §5); the lookup's `may_be_truncated` compares it with remaining rows.
        let expected_rows = u16::try_from(addressing.recipients.len()).unwrap_or(u16::MAX);
        let roster_names = live_names_hint(&sources.roster);
        let unknown_pcs = match scope {
            ResolveScope::All => unknown_directory_pcs(&sources.pcs),
            ResolveScope::LocalOnly => Vec::new(),
        };
        // ADR-0390: the receiver refuses a whole mail whose contract fields break its rules, so remote rows of such a send fail here instead.
        let remote_meta_refusal = validate_inbound_contract(meta).err().map(|r| r.reason);

        let now = Instant::now();
        let mut plans: Vec<RecipientPlan> = Vec::with_capacity(addressing.recipients.len());
        let mut park_effects = ParkSideEffects::default();
        let mut retirements = RetirementLog::default();
        let mut duplicate_contracts: Vec<String> = Vec::new();
        // One mail per PC, rows in send order (ADR-0393).
        let mut outbound: Vec<OutboundMail> = Vec::new();
        let mut remote_capped = 0usize;

        {
            let mut st = self.state.lock().expect("messaging state poisoned");
            // ★The id collision check is the first side-effect point★ (zero-side-effect bounce — `SendReject::IdCollision`). It catches only ids already in the ledger; two sends
            // drawing the same value at once can both pass (36^8 space, damage = history aliasing, keys are `(msg_id, recipient)`), so no reservation is made.
            if st.ledger.msg_id_in_use(msg_id) {
                return Err(SendReject::IdCollision);
            }

            // ── pass A: per-recipient acceptance decision ────────────────
            for (i, r) in addressing.recipients.iter().enumerate() {
                // 2-a) Entrance branches (spec §5, ADR-0116 decision 1). ★Asleep = accepted★ — the re-appearance flush picks it up (or the ring after the park, 3 below).
                let (recipient_id, live) = match admission(r, &roster_names, &unknown_pcs) {
                    Admission::Local { id, live } => (id, live),
                    Admission::Remote {
                        node,
                        pc_name,
                        name,
                        link,
                    } => {
                        // ★Remote row (ADR-0393 decision 1)★: no contract here, recorded `RemotePending` with its tag (the row index), handed to the port after the lock.
                        //   Not sent: a PC without a live link (`PEER_OFFLINE`, ADR-0391 decision 1-5), a sender name the receiver would refuse (`NAME_TOO_LONG`), a token or
                        //   contract fields the receiver would refuse — which would sink the other rows of that PC's mail (ADR-0390), no remote wiring.
                        let refusal = match link {
                            PcLink::Connected => None,
                            other => Some((
                                FailCode::PeerOffline,
                                peer_offline_hint(&r.display, pc_name, other),
                            )),
                        }
                        .or_else(|| {
                            (!remote_name_ok(sender_name))
                                .then(|| (FailCode::NameTooLong, name_too_long_hint(&r.display)))
                        })
                        .or_else(|| {
                            (name.len() > REMOTE_NAME_MAX_BYTES).then(|| {
                                (
                                    FailCode::RecipientNotFound,
                                    remote_token_too_long_hint(&r.display, pc_name),
                                )
                            })
                        })
                        .or_else(|| {
                            remote_meta_refusal.as_deref().map(|why| {
                                (
                                    FailCode::RemoteRefused,
                                    remote_meta_hint(&r.display, pc_name, why),
                                )
                            })
                        })
                        .or_else(|| {
                            // ADR-0390: the other PC refuses a mail of more than `MAX_REMOTE_ROWS` rows whole — the rows past it fail here.
                            let planned = outbound
                                .iter()
                                .find(|m| m.node == node)
                                .map_or(0, |m| m.rows.len());
                            (planned >= MAX_REMOTE_ROWS).then(|| {
                                (FailCode::RemoteLimit, remote_rows_hint(&r.display, pc_name))
                            })
                        })
                        .or_else(|| {
                            self.remote.is_none().then(|| {
                                (
                                    FailCode::PeerOffline,
                                    peer_offline_hint(&r.display, pc_name, PcLink::Offline),
                                )
                            })
                        });
                        if let Some((code, hint)) = refusal {
                            st.ledger.record_with_expected(
                                msg_id,
                                sender_name,
                                from.peer_id,
                                r.name(),
                                None,
                                body,
                                DeliveryStatus::Failed,
                                now,
                                expected_rows,
                            );
                            plans.push(RecipientPlan::Failed { code, hint });
                            continue;
                        }
                        // The row index fits: a send's rows are bounded by its request size, far below `u32::MAX`.
                        let tag = i as u32;
                        st.ledger.record_remote(
                            msg_id,
                            sender_name,
                            from.peer_id,
                            r.name(),
                            body,
                            now,
                            expected_rows,
                            RemoteSend {
                                node,
                                pc_name: pc_name.to_string(),
                                tag,
                                sent_to: name.to_string(),
                                reply_by: if meta.request {
                                    meta.reply_by.zip(meta.reply_by_raw.clone())
                                } else {
                                    None
                                },
                                closes: meta.reply_to.clone(),
                            },
                        );
                        // ADR-0393 decision 5: a reply to a remote requester closes its contract at verdict time; until then no overdue report.
                        if let Some(in_reply_to) = &meta.reply_to {
                            st.ledger.hold_reply(in_reply_to, from.peer_id, now);
                        }
                        let row = OutboundRow {
                            tag,
                            to: name.to_string(),
                        };
                        match outbound.iter_mut().find(|m| m.node == node) {
                            Some(m) => m.rows.push(row),
                            None => outbound.push(OutboundMail {
                                id: msg_id.to_string(),
                                node,
                                from,
                                sender_name: sender_name.to_string(),
                                rows: vec![row],
                                body: body.to_string(),
                                meta: meta.clone(),
                            }),
                        }
                        plans.push(RecipientPlan::Remote {
                            pc_name: pc_name.to_string(),
                        });
                        continue;
                    }
                    Admission::Reject(code, hint) => {
                        // ★A failed recipient stays in the ledger too (spec §5)★ — it is a terminal row, so it moves no further.
                        st.ledger.record_with_expected(
                            msg_id,
                            sender_name,
                            from.peer_id,
                            r.name(),
                            None,
                            body,
                            DeliveryStatus::Failed,
                            now,
                            expected_rows,
                        );
                        plans.push(RecipientPlan::Failed { code, hint });
                        continue;
                    }
                };

                // 2-b) ★Parking opens a contract too — asleep included (spec §3 item 2, ADR-0116 decision 1)★: it will be injected someday, so the reply obligation and deadline sweep apply.
                let mut contract: PendingContract = None;
                if meta.request {
                    let reply_by = meta.reply_by.zip(meta.reply_by_raw.clone());
                    match st.ledger.open_request(
                        msg_id,
                        sender_name,
                        from.peer_id,
                        r.name(),
                        recipient_id,
                        reply_by,
                        now,
                    ) {
                        OpenOutcome::Opened => {
                            contract =
                                Some(open_reservation(&mut st, self, msg_id, recipient_id, None))
                        }
                        // Under cap pressure the oldest retirable contract got a retirement-pending mark (mark-and-sweep, ADR-0108); removal happens in the commit below, reverted if
                        //   this recipient ends in failure.
                        OpenOutcome::OpenedAfterMarking(rc) => {
                            contract = Some(open_reservation(
                                &mut st,
                                self,
                                msg_id,
                                recipient_id,
                                Some(rc),
                            ))
                        }
                        // Recipients were already de-duplicated in the resolution step, so a duplicate `(id, recipient)` is unreachable.
                        OpenOutcome::DuplicateId => duplicate_contracts.push(r.name().to_string()),
                        OpenOutcome::Full => {
                            st.ledger.record_with_expected(
                                msg_id,
                                sender_name,
                                from.peer_id,
                                r.name(),
                                Some(recipient_id),
                                body,
                                DeliveryStatus::Failed,
                                now,
                                expected_rows,
                            );
                            plans.push(RecipientPlan::Failed {
                                code: FailCode::RequestCapacity,
                                hint: format!(
                                    "Too many replies are still outstanding, so the daemon could not open a reply contract for '{}' — it was NOT delivered. Send it as a plain notification, or wait for earlier requests to be answered or to time out.",
                                    r.display
                                ),
                            });
                            continue;
                        }
                    }
                    // ADR-0393 decision 4: a request from another PC keeps the requester's node (from the link) for the overdue report.
                    if let (Some(node), Some(_)) = (from.node, &contract) {
                        st.ledger.attach_requester_node(msg_id, recipient_id, node);
                    }
                }

                // 2-c) ★Enqueue is unconditional (ADR-0125, spec §5 — load-bearing)★: the entrance checks neither busy nor what is ahead; it puts the item on the queue tail.
                //      A gate here revives direct send, loosens order from enqueue order and brings back seat reservation and joining — running the overhaul backwards.
                //      ★The only axis is the mailbox limit★, so every send passes the cap (`MAILBOX_FULL` increasing is a design consequence — spec §5).
                if st.mailbox.can_admit(recipient_id, ParkKind::Message) {
                    plans.push(RecipientPlan::Park {
                        recipient_id,
                        contract,
                        live,
                    });
                    continue;
                }
                // Revert the contract just opened (no ghost overdue notice for a request never delivered).
                if let Some(res) = contract {
                    res.rollback(&mut st);
                }
                st.ledger.record_with_expected(
                    msg_id,
                    sender_name,
                    from.peer_id,
                    r.name(),
                    Some(recipient_id),
                    body,
                    DeliveryStatus::Failed,
                    now,
                    expected_rows,
                );
                plans.push(RecipientPlan::Failed {
                    code: FailCode::MailboxFull,
                    hint: mailbox_full_hint(&r.display),
                });
            }

            // ADR-0393: the remote store is pruned once per send that added to it.
            if !outbound.is_empty() {
                remote_capped = st.ledger.prune_remote(now);
            }

            // ── Envelope `to` freeze (spec §1) ─────────────────────
            let admitted: Vec<bool> = plans
                .iter()
                .map(|p| !matches!(p, RecipientPlan::Failed { .. }))
                .collect();
            let admitted_count = admitted.iter().filter(|ok| **ok).count();
            // ★Freeze `to` **before injection**★: the envelope is assembled at injection time with this material. ★Do not "wrap after the outcome"★ — it would flatten the drain's
            //   `delivered` accounting to pending.
            let fanout_meta = SendMeta {
                to_attr: (admitted_count >= 2).then(|| build_to_attr(&addressing, &admitted)),
                ..meta.clone()
            };

            // ── pass B: the actual enqueue ─────────────────
            let park_targets: Vec<usize> = plans
                .iter()
                .enumerate()
                .filter_map(|(i, p)| matches!(p, RecipientPlan::Park { .. }).then_some(i))
                .collect();
            for i in park_targets {
                let (recipient_id, contract) = match &mut plans[i] {
                    RecipientPlan::Park {
                        recipient_id,
                        contract,
                        ..
                    } => (*recipient_id, contract.take()),
                    _ => unreachable!("park_targets holds only Park"),
                };
                let r = &addressing.recipients[i];
                match park_into(
                    &mut st,
                    ParkRequest {
                        msg_id,
                        sender_name,
                        from,
                        entrance,
                        recipient: recipient_id,
                        recipient_name: r.name(),
                        body,
                        kind: ParkKind::Message,
                        meta: &fanout_meta,
                        expected_rows,
                    },
                    now,
                    &mut park_effects,
                ) {
                    Ok(()) => {
                        if let Some(res) = contract {
                            res.commit(&mut st, &mut retirements);
                        }
                        closing.close_in_lock(&mut st);
                    }
                    // ★Unreachable★: `can_admit` passed under the same lock. Not swallowed — it means store accounting went off, so it degrades to a failure row.
                    Err(ParkError::MailboxFull) => {
                        if let Some(res) = contract {
                            res.rollback(&mut st);
                        }
                        st.ledger.record_with_expected(
                            msg_id,
                            sender_name,
                            from.peer_id,
                            r.name(),
                            Some(recipient_id),
                            body,
                            DeliveryStatus::Failed,
                            now,
                            expected_rows,
                        );
                        plans[i] = RecipientPlan::Failed {
                            code: FailCode::MailboxFull,
                            hint: mailbox_full_hint(&r.display),
                        };
                    }
                }
            }
            // Moving the hook **outside** this critical section would itself create a window and make the test meaningless.
            #[cfg(any(test, feature = "test-harness"))]
            self.fire_accept_hook(&st.ledger);
            drop(st);

            park_effects.log("send");
            log_remote_capped(remote_capped);
            for name in &duplicate_contracts {
                tracing::error!(
                    msg_id = %msg_id,
                    recipient = %name,
                    "reply contract key (msg_id, recipient) duplicated — a wiring defect signal that recipient de-duplication went wrong (ADR-0111 decision 5)"
                );
            }

            // 2-d) Remote mail goes out before the local drains (outside the lock; the port is non-blocking — ADR-0393). A verdict the port reports at once
            //      lands in the ledger and is picked up by `await_remote_answer`.
            if let Some(wiring) = &self.remote {
                for mail in outbound {
                    wiring.port.enqueue(mail);
                }
            }

            // 3) Synchronous drain (outside the lock — ADR-0125 decision 1).
            let mut deferred_inline: Vec<PeerId> = Vec::new();
            let mut results: Vec<RecipientResult> = Vec::with_capacity(plans.len());
            let mut remote_rows: Vec<bool> = Vec::with_capacity(plans.len());
            for (i, plan) in plans.into_iter().enumerate() {
                let display = addressing.recipients[i].display.clone();
                remote_rows.push(matches!(plan, RecipientPlan::Remote { .. }));
                let result = match plan {
                    RecipientPlan::Failed { code, hint } => RecipientResult {
                        to: display,
                        status: SendStatus::Failed,
                        code: Some(code),
                        hint: Some(hint),
                    },
                    // Placeholder until `await_remote_answer` seals the answer.
                    RecipientPlan::Remote { pc_name } => RecipientResult {
                        hint: Some(awaiting_hint(&display, &pc_name)),
                        to: display,
                        status: SendStatus::Pending,
                        code: None,
                    },
                    RecipientPlan::Park {
                        recipient_id,
                        live: false,
                        ..
                    } => {
                        // ★Ring once after the park★: since the snapshot that agent can have appeared and got ready, and both its flushes found an empty queue. With nobody
                        //   there the drain keeps the letter for the re-appearance flush.
                        // ADR-0590
                        self.ring_or_defer(recipient_id, &mut deferred_inline);
                        RecipientResult {
                            to: display.clone(),
                            status: SendStatus::Pending,
                            code: None,
                            hint: Some(park_hint_dormant(&display)),
                        }
                    }
                    RecipientPlan::Park {
                        recipient_id,
                        live: true,
                        ..
                    } => {
                        let report = self.drain_queue(recipient_id, Some(&sources.roster));
                        if report.injected.iter().any(|id| id == msg_id) {
                            RecipientResult {
                                to: display,
                                status: SendStatus::Delivered,
                                code: None,
                                hint: None,
                            }
                        } else {
                            // ★A share that could not go out must keep an occasion to be opened (spec §5)★, but press the doorbell narrowly: in the backed-off case the winner
                            //   echoes it while settling (`deferred_flush`), after a replaced incarnation the drain itself has rung, and pressing because of one's own
                            //   injection failure is forbidden (re-injection to an unreachable recipient — spec §5). Only the gate-caught and not-in-roster-at-drain
                            //   branches press.
                            if !report.retreated
                                && !report.replaced
                                && report.caller_inject_error.is_none()
                            {
                                self.ring_or_defer(recipient_id, &mut deferred_inline);
                            }
                            RecipientResult {
                                to: display.clone(),
                                status: SendStatus::Pending,
                                code: None,
                                hint: Some(pending_hint(&display, &report)),
                            }
                        }
                    }
                };
                results.push(result);
            }

            // ★Retirement metering is recorded **after the outcome loop** (M1)★: the commit moved into pass B and the injection loop, so recording before it would leave the
            //   main-path retirement with no log — under ADR-0108 decision 2 that info log is the only evidence of retirement.
            log_contract_retirements(msg_id, &retirements.real);
            // ★A retirement planned but not done (R2)★ is not counted; left as an anomaly.
            for r in &retirements.phantom {
                tracing::warn!(
                    planned_msg_id = %r.request_id,
                    to = %r.recipient,
                    new_msg_id = %msg_id,
                    "a contract marked for retirement was already gone at commit time — no retirement happened (cap pressure was relieved one time less)"
                );
            }

            // 4) The inline drain of the doorbell-unwired assembly (the `ring_or_defer` division of labor). ★Not a direct send★ (spec §5 exception): the sending thread runs the
            //    shared drain routine on the spot (also what makes kernel unit tests deterministic); ripping it out makes the harness nondeterministic and cuts the normal path.
            for id in deferred_inline {
                self.flush_for_agent(id);
            }

            // 5) Reply contract handling (spec §3 item 7-④, ADR-0116 decision 2, ADR-0118).
            // ★Why three branches (load-bearing — the ledger must not lie in either direction)★:
            //   - Unconditional close claimed a message that never arrived as `replied` (requester died → the contract closed, `reply_owed_by_me` vanished, no deadline notice).
            //   - Keeping it open regardless of reason left a contract with nowhere to go forever.
            //   - Ratified: **parking is also acceptance** — replies piling up for an asleep requester fulfil the replier's obligation; if the requester is deleted later and the parked
            //     item is cleared as `RECIPIENT_DELETED` the contract stays `replied` (contract axis = "did they answer", delivery axis = "did it arrive", spec §6). Only when the
            //     requester name is nowhere (`RECIPIENT_NOT_FOUND`) does it close as a failure. Mailbox full, duplicate name and unreachable are the environment of that moment
            //     and a retry may succeed, so no-op (closing would leave "reply failed" forever even if the retry delivered).
            // ★Codes that cannot occur on the reply path★: `REQUEST_CAPACITY` (reply opens no contract; `reply_to`↔`request` are exclusive) and `RECIPIENT_DELETED` (lookup-time only) — no branch.
            // ★Remote rows are left out★: their outcome is not known yet, so the verdict entry closes by the same rule (ADR-0393 decision 5). A reply whose only
            //   row is remote has nothing to decide here.
            // ADR-0116, ADR-0118, ADR-0393
            let local_results: Vec<RecipientResult> = results
                .iter()
                .zip(&remote_rows)
                .filter(|(_, remote)| !**remote)
                .map(|(r, _)| r.clone())
                .collect();
            if let (Some(in_reply_to), false) = (&meta.reply_to, local_results.is_empty()) {
                match (closing.done, reply_disposition(&local_results)) {
                    // Accepted → already closed in-lock. Only the result is logged outside the lock.
                    (Some(outcome), _) => log_reply_close(outcome, in_reply_to, sender_name),
                    // ADR-0391: a requester on another PC whose directory is unknown this run was not searched — "not found" is not "gone".
                    (None, ReplyDisposition::RequesterGone)
                        if self.requester_pc_unsearched(in_reply_to, from.peer_id, &sources) =>
                    {
                        tracing::debug!(
                            in_reply_to,
                            "reply not delivered — the requester's PC has an unknown directory this run, so the contract stays open (no-op)"
                        )
                    }
                    (None, ReplyDisposition::RequesterGone) => {
                        self.fail_reply_contract(in_reply_to, sender_name, from.peer_id)
                    }
                    (None, ReplyDisposition::NoOp) => tracing::debug!(
                        in_reply_to,
                        "reply failed for a temporary reason (mailbox full · same name) — the contract **stays open** (no-op). A retry closes it on the normal path (spec §3 item 7-④)"
                    ),
                    // ★Accepted row without the in-lock close = a wiring defect★: every accept branch goes through `close_in_lock`, so unreachable; recorded rather than passed over
                    //   (a deadline notice would go out with the contract unclosed).
                    (None, ReplyDisposition::Accepted) => tracing::error!(
                        in_reply_to,
                        replier = %sender_name,
                        "the reply was accepted but closing the contract did not happen in the critical section — accept-branch wiring missing (review fix D2)"
                    ),
                }
            }
            Ok(SendOutcome {
                results,
                token_rows: addressing
                    .tokens
                    .iter()
                    .map(|t| match t {
                        AddressToken::Name { row } => Some(*row),
                        AddressToken::Group { .. } => None,
                    })
                    .collect(),
                row_ids: addressing.recipients.iter().map(|r| r.id()).collect(),
            })
        }
    }

    /// ★Reply contract close★ — strict matching, contract chosen on the replier basis (ADR-0111 decision 5). The result only changes **logging** (no effect on delivery or
    /// the response — spec §3 item 7-②). No new error for `NoMatch`/`AlreadyClosed`: unfixable, and a bounce would retry an already-delivered message (duplicate).
    /// ★Test-seam only — production does not use this verb (review fix D2)★: production closes in the very lock span that recorded the acceptance via
    /// `ReplyClosing::close_in_lock` (canonical rationale in that struct header); split across two locks a delete cleanup in between would close the contract as
    /// `reply_failed` ("accepted but reply failed"). Hence `cfg(test)` alone (the `test-harness` feature alone has no caller) — in a production build the
    /// "simpler" verb would revive that race.
    #[cfg(test)]
    pub(super) fn close_reply_contract(
        &self,
        in_reply_to: &str,
        replier_name: &str,
        replier_id: PeerId,
    ) {
        let outcome = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            st.ledger
                .close_on_reply(in_reply_to, replier_id, Instant::now())
        };
        log_reply_close(outcome, in_reply_to, replier_name);
    }

    /// ★Reply contract **failure close** (spec §3 item 7-④, ADR-0116 decision 2, ADR-0118 decision 1)★ — only when the reply row was `RECIPIENT_NOT_FOUND` (requester in
    /// neither roster nor profiles). Closes the contract axis only: the reply's failure row is already recorded and the original request stays `delivered` (spec §6; no
    /// `delivered → reply_failed` transition). ★Unlike the accept branch, splitting the lock is safe (D2)★: no acceptance here, so a delete cleanup closing the same
    /// contract in between gives the same outcome. `replier_name` is logging only — the contract is chosen by `replier_id` (ADR-0309).
    // ADR-0116, ADR-0118
    fn fail_reply_contract(&self, in_reply_to: &str, replier_name: &str, replier_id: PeerId) {
        let outcome = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            st.ledger
                .fail_on_undeliverable_reply(in_reply_to, replier_id)
        };
        log_reply_fail(outcome, in_reply_to, replier_name);
    }

    /// Is the replier's contract owed to a requester on a listed PC whose directory is unknown this run (so a bare-name reply could not find it).
    // ADR-0391
    fn requester_pc_unsearched(
        &self,
        in_reply_to: &str,
        replier_id: PeerId,
        sources: &AddressingSources,
    ) -> bool {
        let node = {
            let st = self.state.lock().expect("messaging state poisoned");
            st.ledger.requester_node(in_reply_to, replier_id)
        };
        node.is_some_and(|n| {
            sources
                .pcs
                .iter()
                .any(|pc| pc.node == n && pc.directory.is_none())
        })
    }
}

/// What the send pipeline knows beyond the response rows — the remote entrance maps its rows back through it (the per-row kernel result:
///   each input token's row index and the row's resolved id).
// ADR-0393
pub(super) struct SendOutcome {
    pub(super) results: Vec<RecipientResult>,
    /// Per input token: its row (`None` for an `@` token).
    pub(super) token_rows: Vec<Option<usize>>,
    /// Per row: the resolved agent id (`None` = unresolved or remote).
    pub(super) row_ids: Vec<Option<PeerId>>,
}

/// The **decision result** for one recipient (decided inside the lock, carried out outside). ★Why split decision and execution★: enqueue and the ledger finish atomically in the lock
/// (no "looks-empty" queue window — `drain_queue`), and injection must never run in the lock (a port call). ★Only two branches (ADR-0125)★: identity holds → unconditional enqueue
/// (`Park`), else a failure row — the "inject right now" branch (old `Deliver`) left with the direct-send shortcut; reviving it skips enqueue and loosens order.
enum RecipientPlan<'a> {
    Park {
        /// Queue key = the receiving agent id (ADR-0309 — the session id if alive, the profile id if asleep).
        recipient_id: PeerId,
        /// ★`false` = asleep in the snapshot (ADR-0116 decision 1)★: no live entity to drain to; delivery happens in the appearance drain the roster diff opens when that id
        /// returns, or in the drain rung after the park if it returned meanwhile.
        live: bool,
        contract: PendingContract<'a>,
    },
    /// Failure for this recipient only (ledger terminal recorded) — nothing to do outside the lock; the others go through.
    Failed { code: FailCode, hint: String },
    /// Recorded `RemotePending` and handed to the remote port — its answer row comes from `await_remote_answer` (ADR-0393).
    Remote { pc_name: String },
}

/// ★The single decision point of the entrance 3 branches (spec §5, ADR-0116 decision 1)★ — accepted → (receiving id, alive?), failed → (code, hint). Alive = delivery target; asleep = parking
/// (accepted); duplicate names = `RECIPIENT_AMBIGUOUS`; not found = `RECIPIENT_NOT_FOUND` (no parking). ★A live session is a delivery target even with no turn signal (decision 7)★ — do not revive `RECIPIENT_UNREACHABLE`.
/// ★Remote (ADR-0391)★: an agent on another PC is a fourth branch; whether it is sent is the caller's (link, sender name). Not found also names the
///   listed PCs whose directory is unknown this run (`unknown_pcs`), since those were not searched.
// ADR-0116, ADR-0391
fn admission<'r>(
    r: &'r ResolvedRecipient,
    roster_names: &str,
    unknown_pcs: &[String],
) -> Admission<'r> {
    match &r.to {
        Resolution::Live(a) => Admission::Local {
            id: a.id,
            live: true,
        },
        Resolution::Dormant { id, .. } => Admission::Local {
            id: *id,
            live: false,
        },
        Resolution::Remote {
            node,
            pc_name,
            name,
            link,
        } => Admission::Remote {
            node: *node,
            pc_name,
            name,
            link: *link,
        },
        Resolution::Ambiguous { count, layer } => Admission::Reject(
            FailCode::RecipientAmbiguous,
            ambiguous_hint(&r.display, *count, layer.label()),
        ),
        Resolution::RemoteAmbiguous { candidates } => Admission::Reject(
            FailCode::RecipientAmbiguous,
            cross_pc_ambiguous_hint(&r.display, candidates),
        ),
        Resolution::NotFound => {
            let mut hint = format!(
                "No agent named '{}' exists right now — not running and no saved agent by that name, so nothing was queued for it (fix the name, or create/spawn it and send again). Live agents: {roster_names}.",
                r.display
            );
            if !unknown_pcs.is_empty() {
                hint.push_str(&format!(
                    " Not searched — PCs whose agent list is not known yet (not linked since this daemon started): {}; to reach an agent there, write name@pc.",
                    unknown_pcs.join(", ")
                ));
            }
            Admission::Reject(FailCode::RecipientNotFound, hint)
        }
    }
}

enum Admission<'r> {
    Local {
        id: PeerId,
        live: bool,
    },
    Remote {
        node: NodeRef,
        pc_name: &'r str,
        name: &'r str,
        link: PcLink,
    },
    Reject(FailCode, String),
}

/// ★The contract-handling branch of a reply send (spec §3 item 7-④)★ — `handle_send` step 5 branches on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplyDisposition {
    /// Accepted (`delivered`|`pending`) → `replied`. **Parking is acceptance too.**
    Accepted,
    /// The requester name is nowhere (`RECIPIENT_NOT_FOUND`) → `reply_failed` failure close.
    RequesterGone,
    /// Any other failure (`MAILBOX_FULL`·`RECIPIENT_AMBIGUOUS`, and the remote codes that fail at send time: `PEER_OFFLINE`·`NAME_TOO_LONG`·
    /// `REMOTE_REFUSED` for contract fields refused before sending) → **no-op** (stays open). An over-long remote token fails at send time as
    /// `RECIPIENT_NOT_FOUND` and so counts as `RequesterGone`.
    NoOp,
}

/// ★Reply outcome decision (spec §3 item 7-④, ADR-0116 decision 2)★ — from the response rows only (ledger not re-read). A reply has exactly 1 recipient (spec §3 item 7-①, ingress-enforced), yet this
/// decides from the row list: `handle_send` is pub and another assembly may pass several rows, where "accepted if any accepted" is the only safe reading (one reply arrived = duty fulfilled).
/// ★`RECIPIENT_NOT_FOUND` counts only when every row failed★.
// ADR-0116
pub(super) fn reply_disposition(results: &[RecipientResult]) -> ReplyDisposition {
    if results.iter().any(|r| r.status != SendStatus::Failed) {
        return ReplyDisposition::Accepted;
    }
    if results
        .iter()
        .any(|r| r.code == Some(FailCode::RecipientNotFound))
    {
        return ReplyDisposition::RequesterGone;
    }
    ReplyDisposition::NoOp
}

/// ★Finishes the reply contract close **in the same critical section as the acceptance record** (review fix D2, load-bearing)★. ★Blocks the reversal "accepted but contract `reply_failed`"★ (violates the
/// ratified "acceptance = completion, no reversal"): the old wiring parked the reply under lock A, released, then closed `replied` under lock B; a **delete cleanup** (`handle_profile_deleted`) between the
/// locks closes the contract as `reply_failed` (requester deleted) and the late close backs off with `AlreadyClosed` — "reply received as `pending`, contract reply-failed". Parking does not call inject, so there is
/// no reason to split the locks. ★Since ADR-0125 the acceptance branch is enqueue alone★: the single enqueue lock is the acceptance point and closing inside it makes atomicity hold on every branch; the
/// following drain's promotion to delivery is the delivery axis. (Rejected alternative: a mid-flight marker blocking cleanup — new state that, if leaked, leaves the contract never closed; this has zero new state.)
/// ★Idempotent★: once `done` is filled it does not close again (multi-recipient reply: the first acceptance closes, the rest are no-ops — same direction as `reply_disposition`).
/// ★Caveat — idempotency does not distinguish outcome kinds (harmless now, future trap; review fix N-nit)★: `NoMatch` is also recorded as "closed". Harmless today because the entrance forces exactly 1 recipient
/// on a reply (`control/ingress.rs` rule 2, spec §3 item 7-①); but `handle_send` is pub, so a caller skipping that enforcement could have an earlier row's `NoMatch` hide a later row's real match. To allow
/// multi-row replies narrow this to success outcomes (`Closed`/`ClosedHistoryAnomaly`), leaving `NoMatch` as "not yet closed". ★Logging is outside the lock★: the caller logs via `log_reply_close`.
// ADR-0116, ADR-0118, review fix D2
struct ReplyClosing<'a> {
    /// `Some` = this send is a reply (that contract id). `None` = this device is a complete no-op.
    in_reply_to: Option<&'a str>,
    /// The only axis that picks the contract (ADR-0309 — no name-fallback comparison).
    replier_id: PeerId,
    /// If already closed, that result (for logging outside the lock + blocking a re-close).
    done: Option<ReplyOutcome>,
}

impl ReplyClosing<'_> {
    fn close_in_lock(&mut self, st: &mut MessagingState) {
        let Some(in_reply_to) = self.in_reply_to else {
            return;
        };
        if self.done.is_some() {
            return;
        }
        self.done = Some(
            st.ledger
                .close_on_reply(in_reply_to, self.replier_id, Instant::now()),
        );
    }
}

/// ★Logging the reply contract close result (**only outside the lock**)★ — the result only changes logging (no effect on delivery or the response, spec §3 item 7-②).
/// - `Closed` = normal (that replier's first valid reply); other recipients' contracts stay open (no reply-all).
/// - `ClosedHistoryAnomaly` = contract closed but history could not take `Delivered → Replied` (e.g. the reply was processed before the original, still `pending`); tracking is canonical, so only **observed**.
/// - `NoMatch`/`AlreadyClosed` = wrong id, not my contract, or already closed — a **normal path** (the reply itself was already delivered/parked); no new error for the sender (unfixable; a bounce would retry a delivered message).
pub(super) fn log_reply_close(outcome: ReplyOutcome, in_reply_to: &str, replier_name: &str) {
    match outcome {
        ReplyOutcome::Closed => {}
        ReplyOutcome::ClosedHistoryAnomaly { from } => tracing::warn!(
            in_reply_to,
            history_status = ?from,
            "the reply closed the contract but the history could not transition to Replied (illegal edge) — the contract's source of truth is the tracking entry; only the history is not updated (ADR-0103)"
        ),
        ReplyOutcome::NoMatch => tracing::debug!(
            in_reply_to,
            replier = %replier_name,
            "reply_to does not point to an open request of this replier — message delivered normally, no contract closed (spec §3 item 7-②. Contracts are picked only by replier id — ADR-0309)"
        ),
        ReplyOutcome::AlreadyClosed => tracing::debug!(
            in_reply_to,
            replier = %replier_name,
            "an additional reply to an already closed contract — message delivered normally, no-op (spec §3 item 7-③)"
        ),
    }
}

/// Logging a reply-failure close result (outside the lock) — `fail_reply_contract` and the verdict entry's close share it.
pub(super) fn log_reply_fail(outcome: ReplyFailOutcome, in_reply_to: &str, replier_name: &str) {
    match outcome {
        ReplyFailOutcome::Failed => tracing::info!(
            in_reply_to,
            replier = %replier_name,
            "reply confirmed unreachable (the requester name exists nowhere) — contract terminated as failed with reply_failed (removed from the open list · deadline sweep · 512 count, history kept — ADR-0116 decision 2)"
        ),
        ReplyFailOutcome::NoMatch => tracing::debug!(
            in_reply_to,
            replier = %replier_name,
            "reply_to does not point to an open contract of this replier — no contract to terminate (normal path, spec §3 item 7-②)"
        ),
        ReplyFailOutcome::AlreadyClosed => tracing::debug!(
            in_reply_to,
            replier = %replier_name,
            "contract already terminated — not reverted (no-op, spec §3 items 7-③/7-④)"
        ),
        ReplyFailOutcome::GuardHeld => tracing::debug!(
            in_reply_to,
            replier = %replier_name,
            "contract marked provisional·retiring, so failure termination is not applied — its lifetime is owned by that guard (ADR-0118 decision 3, no-op)"
        ),
    }
}
