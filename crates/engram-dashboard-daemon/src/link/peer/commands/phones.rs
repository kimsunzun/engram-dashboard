//! The `phone.*` handlers — declared with their `peer.*` siblings (`commands.rs`), whose gate decides who may call them.
// ADR-0552, ADR-0553

use std::sync::Arc;

use engram_dashboard_command::{
    blocking_handler, CommandError, CommandFuture, CommandTable, ErrorCode,
};

use super::super::approvals::{quote, Approvals, PeerCaller};
use super::super::gate::Visitor;
use super::super::id::PeerId;
use super::super::runtime::{EndpointView, PeerSnapshot};
use super::super::store::{PeerError, PeerStatus};
use super::super::trusted::{check_phone_name, TrustedPhone};
use super::{
    access, caller_word, endpoint_error_text, endpoint_words, knock_row, parse_id, pc_word,
    phone_row, refused, running, state_word, PhoneAddArgs, PhoneAddOk, PhoneIgnoreArgs,
    PhoneIgnoreOk, PhoneListArgs, PhoneListOk, PhoneRemoveArgs, PhoneRemoveOk, PhoneRenameArgs,
    PhoneRenameOk, PhoneSetAccessArgs, PhoneSetAccessOk, NOT_RUNNING, PHONE_ADD, PHONE_IGNORE,
    PHONE_LIST, PHONE_REMOVE, PHONE_RENAME, PHONE_SET_ACCESS,
};

pub(super) fn plug(table: &mut CommandTable, approvals: &Arc<Approvals>) {
    let a = approvals.clone();
    table
        .insert(
            PHONE_LIST,
            blocking_handler(move |_: PhoneListArgs| Ok(list(&a))),
        )
        .expect("could not plug phone.list into the table");
    let a = approvals.clone();
    table
        .insert(
            PHONE_ADD,
            blocking_handler(move |args: PhoneAddArgs| add(&a, args)),
        )
        .expect("could not plug phone.add into the table");
    let a = approvals.clone();
    table
        .insert(
            PHONE_RENAME,
            blocking_handler(move |args: PhoneRenameArgs| rename(&a, args)),
        )
        .expect("could not plug phone.rename into the table");
    let a = approvals.clone();
    table
        .insert(
            PHONE_REMOVE,
            blocking_handler(move |args: PhoneRemoveArgs| remove(&a, args)),
        )
        .expect("could not plug phone.remove into the table");
    let a = approvals.clone();
    table
        .insert(
            PHONE_IGNORE,
            blocking_handler(move |args: PhoneIgnoreArgs| ignore(&a, args)),
        )
        .expect("could not plug phone.ignore into the table");
    let a = approvals.clone();
    table
        .insert(
            PHONE_SET_ACCESS,
            blocking_handler(move |args: PhoneSetAccessArgs| set_access(&a, args)),
        )
        .expect("could not plug phone.setAccess into the table");
}

fn list(approvals: &Approvals) -> PhoneListOk {
    let Some(ops) = approvals.ops() else {
        return PhoneListOk {
            access: false,
            id: None,
            state: "not_started".to_string(),
            reason: Some(NOT_RUNNING.to_string()),
            endpoint: "off".to_string(),
            endpoint_error: None,
            phones: Vec::new(),
            knocks: Vec::new(),
            actions: Vec::new(),
        };
    };
    let snapshot = ops.snapshot();
    let (endpoint, endpoint_error) = endpoint_words(&snapshot.endpoint);
    PhoneListOk {
        access: access(&snapshot),
        id: snapshot.id.map(|id| id.to_text()),
        state: state_word(&snapshot.status).to_string(),
        reason: (snapshot.status != PeerStatus::Ready).then(|| snapshot.status.to_string()),
        endpoint: endpoint.to_string(),
        endpoint_error,
        phones: snapshot.phones.iter().map(phone_row).collect(),
        knocks: snapshot
            .knocks
            .iter()
            .filter(|knock| knock.visitor == Visitor::Phone)
            .map(|knock| knock_row(&snapshot, knock))
            .collect(),
        actions: actions(&snapshot),
    }
}

/// What the person at the PC has to do about the phones.
pub(super) fn actions(snapshot: &PeerSnapshot) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(network) = &snapshot.network {
        if network.phones_may_link() && !network.any_method() {
            out.push("phones may connect, but no connection method is on, so none can — peer.setNetwork turns one on".to_string());
        } else if network.phones_may_link() && network.active_relay().is_none() && !network.direct {
            out.push("away from this network, phones need the relay server — peer.setNetwork --relay_on true (the phone must use the same one)".to_string());
        } else if !network.phones_may_link() && !snapshot.phones.is_empty() {
            out.push("phones are listed, but \"Allow phones to connect\" is off — only the user turns it on, in the app on this PC".to_string());
        }
    }
    if snapshot
        .knocks
        .iter()
        .any(|knock| knock.visitor == Visitor::Phone)
    {
        out.push("phones that are not on the list ask to connect (knocks of kind phone) — only the user adds one, in the app on this PC, after comparing the ID with the one the phone shows".to_string());
    }
    out
}

fn add(approvals: &Approvals, args: PhoneAddArgs) -> Result<PhoneAddOk, CommandError> {
    let ops = running(approvals)?;
    let id = parse_id(&args.id)?;
    let name = args.name.trim().to_string();
    check_phone_name(&name)
        .map_err(|why| CommandError::invalid_argument(format!("name: {why}")))?;
    ops.add_phone(TrustedPhone {
        id,
        name: name.clone(),
    })
    .map_err(refused)?;
    Ok(PhoneAddOk {
        id: id.to_text(),
        name,
        message: format!(
            "added — a phone on the list can do everything this app does; {}",
            reach(&ops.snapshot())
        ),
    })
}

/// Whether the listed phones get through now, and what stops them, as the state says it. ★Read after the change it is told with★: the switch alone
///   does not make a phone connect.
fn reach(snapshot: &PeerSnapshot) -> String {
    if snapshot.status != PeerStatus::Ready {
        return format!("no phone can connect now — {}", snapshot.status);
    }
    let network = snapshot.network.as_ref();
    if !network.is_some_and(|network| network.phones_may_link()) {
        return "\"Allow phones to connect\" is off, so phones cannot connect until it is turned on".to_string();
    }
    if !network.is_some_and(|network| network.any_method()) {
        return "but no connection method is on, so phones cannot connect until one is (peer.setNetwork)".to_string();
    }
    match &snapshot.endpoint {
        EndpointView::Up { .. } => "phones on the list can connect now".to_string(),
        EndpointView::Off => "phones on the list can connect once this PC's endpoint is up (phone.list shows it under endpoint)".to_string(),
        EndpointView::Error(e) => format!(
            "but this PC's endpoint does not run, so phones cannot connect now — {}",
            endpoint_error_text(e)
        ),
    }
}

fn rename(approvals: &Approvals, args: PhoneRenameArgs) -> Result<PhoneRenameOk, CommandError> {
    let ops = running(approvals)?;
    let id = pick(&ops.snapshot(), args.name.as_deref(), args.id.as_deref())?;
    let name = args.new_name.trim().to_string();
    check_phone_name(&name)
        .map_err(|why| CommandError::invalid_argument(format!("new_name: {why}")))?;
    ops.rename_phone(&id, name.clone()).map_err(refused)?;
    Ok(PhoneRenameOk {
        id: id.to_text(),
        name,
        message: "renamed — a connection it has stays".to_string(),
    })
}

fn remove(approvals: &Approvals, args: PhoneRemoveArgs) -> Result<PhoneRemoveOk, CommandError> {
    let ops = running(approvals)?;
    let id = pick(&ops.snapshot(), args.name.as_deref(), args.id.as_deref())?;
    let removal = ops.remove_phone(&id).map_err(refused)?;
    let name = quote(&removal.removed.name);
    let (saved, message) = match removal.saved {
        Ok(()) => (
            true,
            format!("removed phone {name} — a connection it had is closed and it is refused from now on; what it had already started goes on (agent.list shows the agents)"),
        ),
        // ADR-0552 decision 6: it stays out for this run even though the file kept it.
        Err(e) => (
            false,
            format!("removed phone {name} for this run — a connection it had is closed and it is refused — but the list could not be saved ({e}), so the phone is back after a restart unless a later save succeeds"),
        ),
    };
    Ok(PhoneRemoveOk {
        id: removal.removed.id.to_text(),
        name: removal.removed.name,
        saved,
        message,
    })
}

fn ignore(approvals: &Approvals, args: PhoneIgnoreArgs) -> Result<PhoneIgnoreOk, CommandError> {
    let ops = running(approvals)?;
    let id = parse_id(&args.id)?;
    ops.ignore(Visitor::Phone, &id).map_err(|e| match e {
        PeerError::PhoneNotFound(_) => CommandError::not_found(format!(
            "no phone that asked to connect has the ID {id} — phone.list lists them under knocks (it may have been added, ignored already, or pushed out by newer ones)"
        )),
        other => refused(other),
    })?;
    Ok(PhoneIgnoreOk {
        ignored: true,
        message: format!(
            "ignored phone {} until the daemon restarts — its attempts are refused without a row; phone.add ends the ignore",
            id.grouped()
        ),
    })
}

fn set_access(
    approvals: &Approvals,
    args: PhoneSetAccessArgs,
) -> Result<PhoneSetAccessOk, CommandError> {
    let ops = running(approvals)?;
    if args.enabled {
        let before = ops.switch_phones_on().map_err(refused)?;
        let after = ops.snapshot();
        let mut message = format!("phone access is on; {}", reach(&after));
        // The rule turned it on, not the call as such: with access on already it does not (`NetworkPatch::applied_to`).
        if !before.phones_may_link()
            && !before.lan
            && after.network.as_ref().is_some_and(|network| network.lan)
        {
            message.push_str("; Local network was turned on with it, so this PC's name and ID are visible on the local network");
            // One endpoint serves both, and it is built anew when Local network goes on.
            if before.endpoint_runs() {
                message.push_str("; the links to other PCs restart");
            }
        }
        return Ok(PhoneSetAccessOk {
            access: true,
            saved: true,
            message,
        });
    }
    let (saved, message) = match ops.switch_phones_off().map_err(refused)? {
        Ok(()) => (
            true,
            "phones cannot connect any more — their connections are closed; the list is kept"
                .to_string(),
        ),
        // ADR-0552 decision 6
        Err(e) => (
            false,
            format!("phones cannot connect for this run — their connections are closed — but the setting could not be saved ({e}), so access is on again after a restart unless a later save succeeds"),
        ),
    };
    Ok(PhoneSetAccessOk {
        access: false,
        saved,
        message,
    })
}

/// The listed phone `--name` or `--id` means.
fn pick(
    snapshot: &PeerSnapshot,
    name: Option<&str>,
    id: Option<&str>,
) -> Result<PeerId, CommandError> {
    let wanted = match (name.map(str::trim), id) {
        (Some(name), None) => {
            return snapshot
                .phones
                .iter()
                .find(|row| row.phone.name.to_lowercase() == name.to_lowercase())
                .map(|row| row.phone.id)
                .ok_or_else(|| {
                    CommandError::not_found(format!(
                        "no phone is called {} — phone.list lists them",
                        quote(name)
                    ))
                });
        }
        (None, Some(id)) => parse_id(id)?,
        _ => {
            return Err(CommandError::invalid_argument(
                "name the phone with exactly one of --name or --id",
            ))
        }
    };
    if !snapshot.phones.iter().any(|row| row.phone.id == wanted) {
        return Err(refused(PeerError::PhoneNotFound(wanted)));
    }
    Ok(wanted)
}

/// Does `name` change who may connect as a phone?
pub(super) fn is_change(name: &str) -> bool {
    matches!(
        name,
        PHONE_ADD | PHONE_RENAME | PHONE_REMOVE | PHONE_IGNORE | PHONE_SET_ACCESS
    )
}

/// One such call as it is logged: who asked for what, and how it ended.
pub(super) struct Change {
    command: String,
    caller: String,
    /// The phone `--id` names — only an ID that parses (the argument is an outside string); empty when the call names none, or names it by
    ///   `--name`: then the answer has it.
    phone: String,
}

impl Change {
    pub(super) fn of(name: &str, args: &serde_json::Value, caller: &PeerCaller) -> Self {
        let phone = args
            .get("id")
            .and_then(serde_json::Value::as_str)
            .and_then(|text| PeerId::parse(text.trim()).ok());
        Self {
            command: name.to_string(),
            caller: caller_word(caller),
            phone: pc_word(phone),
        }
    }

    pub(super) fn logged(self, run: CommandFuture) -> CommandFuture {
        Box::pin(async move {
            let out = run.await;
            let code: Option<ErrorCode> = out.as_ref().err().map(CommandError::code);
            let changed = out
                .as_ref()
                .ok()
                .and_then(|answer| answer.get("id"))
                .and_then(serde_json::Value::as_str);
            let phone = changed.unwrap_or(&self.phone);
            tracing::info!(command = %self.command, caller = %self.caller, %phone, refused = ?code, "phone list change");
            out
        })
    }
}
