# ADR-0552: A phone is a client of the daemon with a key and a list of its own over one shared iroh endpoint

- Status: Accepted (2026-12-27, basis: user approval of the structure page 2026-12-27 + the user's order that stages 1 to 3 run without questions; the list shape, the switches and the door are the main session's judgment, reviewed deep by two model families; decisions 4 and 5 made more exact while building, 2026-12-28)
- Related: Amends ADR-0463 (decision 1 one switch means the endpoint runs) · Amends ADR-0390 (decision 1 the reserved control permission) · ADR-0388 (decision 2 reserved `engram/shell/1`) · ADR-0389 (identity = the node key) · ADR-0394 · ADR-0395 (trust boundary = the OS account) · ADR-0464 (unsigned file for last connected) · ADR-0506 (knock rows) · ADR-0551 · `docs/process/S75-mobile-client/trd-phone-link.md` · Amends ADR-0266 (decision 1 for iroh on Android)

## Context

The phone app shows the PC app's screens for the daemons on the user's PCs, from anywhere. The daemon knew two kinds of visitors: the PC app over WS on the same machine, proven by the token file of the OS account, and other PCs over iroh, which may only exchange mail.

## Decision

1. **A phone connects to each PC's daemon directly over iroh with the PC app's own messages** (protocol `engram/shell/1`, the name ADR-0388 reserved), on the same endpoint and the same PC ID as the link between PCs. Each protocol has its own frame limit; the gate knows the protocol before any stream.
2. **It is served by the connection server of the PC app through a door of its own.** The door takes an admission (phone ID, one-time number, revoked mark), never a bare link; the local door keeps its account check and token. The phone's `Auth` frame has an empty token and only its version is checked; which door applies comes from the protocol, never from the empty token.
3. **Phones are a list of their own** (`phones`, `phone_access`) in the signed list file, not a `control` permission of a PC entry. A key is in one list only. Both questions about a changed or foreign list show every phone and the switch.
4. **Registering works as between PCs:** paste the PC's ID on the phone, press Add on the PC. The PC's row shows kind and ID, no name. **Provisional, decision pending:** how a phone proves itself is still to be decided (user 2026-12-28: 「인증이 어떻게 해야될지 결정이 안됐는데?」); until then this stands, its steps in files of their own.
5. **"Allow phones to connect" is a switch of its own, off by default.** The one `enabled` of ADR-0463 becomes three questions: does the endpoint run (PCs or phones on, and a method on) · may PCs link · may phones link. While PCs may not link, `engram/peer/1` is not offered and live PC links are closed. **Switching phones on also turns "Same network" on**, by the rule of ADR-0548 decision 5 for the PCs' switch, and so does adding another PC on the phone for the phone's own methods. PCs and phones share the endpoint, so when Same network goes on with either switch, the live links of the other kind are cut once and come back by themselves.
6. **Removing, switching off, restarting the endpoint and stopping the daemon revoke in memory first:** nothing starts after the mark, a running body finishes, and an admission stays in the book until its last body ended.

## Rejected alternatives

- **A second endpoint for phones** - a second ID the user has to tell apart and a second port. Grounds: code (iroh takes a list of protocols).
- **A second server** - two connection registries, while the command bus relies on connection ids unique in the process. Grounds: code.
- **`permission: control` in the PC list** (reserved by ADR-0390) - an entry with an unknown permission makes an older reader call the whole list corrupt, and one slip in a PC's entry would give full control. The user approved separate lists. Grounds: code · user.
- **One switch for PCs and phones** - it would open full control when the user wants mail between PCs. Grounds: weak (no product read has two such switches), shown to the user in the report.
- **Reading the phone's name before it is added, or a short code to compare** - takes data from a stranger; the ID is the proven key and stands on both screens. Grounds: weak; QR in stage 4 brings the name.
- **A server of our own between phone and PC** - ADR-0392.

## Rationale

- User 2026-12-24 to 27: 「일단 기능은 그냥 pc에서 하듯이 다 되는걸 원하고」 · 「첫 페이지는 그냥 pc 같이 뜨고, iorh 옵션? 에서 그냥 똑같이 연결하면되나? 일단은?」 · on the structure page: 「ㅇㅇ 아키텍처 확인만 하면 될듯」.
- What other products do: `docs/research/mobile-port-and-link-conventions-2026-12-27.md` questions 10 - 13.

## Consequences / invariants

- **Invariant:** no phone frame reaches a handler without an admission, and the admission's mark is read before every start of work.
- **A registered phone equals the PC account**, as the PC app does (ADR-0395): it can start any program there. That is why adding stays with the person at the PC and removal bites at once.
- **A launch that still prepares is accepted work:** when its adapter is not installed yet it goes on after the phone was removed, like an agent that already runs. It stands in the agent list and can be stopped.
- **One exception to ADR-0266 decision 1:** the function that hands Android's JVM context to iroh's name lookup stands in the transport crate's `iroh.rs` under `target_os = "android"`. It is iroh's own function, and iroh types do not leave that module (ADR-0388), so the platform crate cannot hold it.
- Versions must be equal, as between app and daemon; a phone and a PC updated at different times cannot talk until both are (tracked).
