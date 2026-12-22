# PC connection tab copy (U7): English and Korean strings

- **Date:** 2026-12-14. **Branch:** v0.5.0/feat/pc-link-followups. **Unit:** U7 of `docs/process/S37-multi-daemon/trd-pc-link-followups.md`.
- **Builds on:** docs/research/pc-link-followups-conventions-2026-12-10.md §3 ("research" below). Where a row says "Research §3.2" the convention and its source are the ones that report gives for that key.
- **Scope:** every `pcLink.*` and `peers.*` string in `src/i18n/en.ts` and `src/i18n/ko.ts`, and the three English lines with "pair" in `crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs`. Keys unchanged; no key was unused, so none removed.
- **Confidence:** sources marked (read) were downloaded and read in this session; (research) = read for the 2026-12-10 report, not re-read here.

## Sources

| Short name | Source |
|---|---|
| MS-cap | Microsoft Writing Style Guide, Capitalization — https://learn.microsoft.com/en-us/style-guide/capitalization (research) |
| MS-please | Microsoft Writing Style Guide, "please": "Avoid please except in situations where the customer is asked to do something inconvenient or the application or site is to blame" — https://learn.microsoft.com/en-us/style-guide/a-z-word-list-term-collections/p/please (read) |
| W32-text | Windows Win32 UX guide, Style and tone / Text: periods "Place at the end of supplemental instructions, supplemental explanations, or any other static text that forms a complete sentence"; ellipses on labels "Indicate that a task is in progress (for example, "Searching...")"; progress text "a gerund phrase ... ending with an ellipsis"; control labels in quotation marks "only if required to prevent confusion" — https://learn.microsoft.com/en-us/windows/win32/uxguide/text-ui (read) |
| W32-err | Win32 UX guide, Error messages: avoid "please" and "sorry" except as stated — https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error (read) |
| Windows app writing style | "don't blame the user" — https://learn.microsoft.com/en-us/windows/apps/design/style/writing-style (research) |
| Apple HIG Writing | keep a list of common terms and use them consistently — https://developer.apple.com/design/human-interface-guidelines/writing (research) |
| GNOME HIG writing style | ellipsis rule, "words familiar to the people who will be using your app" — https://developer.gnome.org/hig/guidelines/writing-style.html (read) |
| MS-ko | Microsoft Korean localization style guide (kor-kor-StyleGuide.pdf via https://aka.ms/korean-styleguide), §2.1.2 "use —세요 instead of —십시오", plain words over stiff Sino-Korean ones; §2.1 examples "Do you want to continue?" → "계속하시겠습니까?", "…모두 제거하시겠습니까?"; §4.1.10 a "~하세요" / "~합니다" sentence ends with a period; §4.1.12 "Saving text file…" → "텍스트 파일을 저장하는 중…"; §5.4.2 error messages in "~니다" style with a period (read) |
| GNOME-ko | GNOME Text Editor po/ko.po ("_Discard" → "버리기(_D)", "Save Changes?" → "바뀐 내용을 저장합니까?") and GNOME Files (nautilus) po/ko.po ("Loading…" → "읽는 중…", "Permanently Delete %'d Selected Item?" → "…완전히 삭제하시겠습니까?", "Permanently Delete “%s”?" → "…완전히 삭제할까요?") — https://gitlab.gnome.org/GNOME/gnome-text-editor/-/raw/main/po/ko.po , https://gitlab.gnome.org/GNOME/nautilus/-/raw/main/po/ko.po (read) |
| KDE, Syncthing, KDE Connect, Warpinator | as cited in research §1 – §3 |

## 1. English — changed strings

| Key | Old | New | Basis |
|---|---|---|---|
| `pcLink.addPc` | Add another PC | Add PC | Research §3.2 (Syncthing "Add Device"; Windows Settings "Add device"); one label for the button, the dialog and the request kind (Apple HIG Writing: keep a term list). |
| `pcLink.noPcs` | No other PC added yet. | No other PCs added yet. | Research §3.2 (KDE Connect "No devices found", plural). |
| `pcLink.stateRequested` | Connection requested · waiting for the other PC | Waiting for the other PC to add this PC | Research §3.1 O24 (Warpinator "Waiting for two-way connection"; Syncthing "this device must be added on the other side too"); TRD M12. |
| `pcLink.nearbyOff` | Turn on Same network to find PCs nearby | Turn on “Same network” to find PCs nearby. | W32-text: a period ends static text that forms a complete sentence; a control label in running text goes in quotation marks when it would otherwise be confusing (as `pcLink.turnOnHint` already does with “Connect with other PCs”). |
| `pcLink.nearbyNone` | No PC found nearby yet. | No PCs found nearby. | Research §3.2 (KDE Connect "No devices found"). |
| `pcLink.knockLast` | last try: {when} | Last attempt: {when} | Research §3.2 (Syncthing "connection attempts"; MS-cap sentence-style capitalization). |
| `pcLink.descLan` | Finds PCs on the same router and announces this PC’s name on the same network. No server is used. | Finds PCs on the same network. This PC’s name, ID and local network addresses are announced to every device on the network. No server is used. | Research §3.1 O23 (Syncthing "announce this device to be found by others"). App style kept: no serial comma (see "Kept on purpose"). |
| `pcLink.idHint` | Copy the ID from Settings › PC connection › This PC on the other PC and paste it here | On the other PC, copy the ID from Settings › PC connection › This PC and paste it here. | W32-text: period on a complete sentence. Location first so "This PC" does not read as the PC the hint is shown on (own reasoning, no source). |
| `pcLink.badId` | Not a valid ID | That is not a valid ID. | W32-text: complete sentence with a period, the same form as the other two field errors beside it; "that ID" as in Syncthing "A device with that ID is already added." |
| `pcLink.ownId` | This is this PC’s own ID | That ID belongs to this PC. | Same form as `badId` / `alreadyAdded` (W32-text periods); states the fact without blame (Windows app writing style: "don't blame the user"). |
| `pcLink.alreadyAdded` | This PC is already added | A PC with that ID is already added. | Research §3.2 (Syncthing "A device with that ID is already added."). |
| `pcLink.noResponse` | No response. Check that the other PC is on and the ID is right. | Could not reach the other PC. Check that it is turned on and the ID is correct. | Research §3.2 (KDE Connect "Device not reachable"; Warpinator "Unable to connect"; MS "turn on"; Windows app writing style: no blame). |
| `pcLink.removeNotSaved` | Could not save the removal. This PC comes back after a restart. | Could not save the removal. The PC will be listed again after the daemon restarts. | "This PC" is the name of the section for the local PC; in the edit dialog the line is about the other PC — Apple HIG Writing (one term, one meaning). "after a restart" named: the daemon restarting is what brings it back ("daemon" is already a UI word in this app — the connection notices say "Could not connect to the daemon."). |
| `pcLink.staysListed` | This PC stays in the list. | The PC stays in the list. | As `removeNotSaved` — "This PC" means the local PC elsewhere (Apple HIG Writing). |
| `pcLink.alreadyRemoved` | This PC was already removed. | The PC was already removed. | As `removeNotSaved` (Apple HIG Writing). |
| `pcLink.noEntry` | This PC was added, but this dialog cannot cancel it. Remove it from the list if you did not mean to add it. | The PC was added, but this dialog cannot cancel it. Remove it from the list if you did not mean to add it. | As `removeNotSaved` (Apple HIG Writing). |
| `pcLink.leaveBody` | The connection methods have changes that are not saved. Save them or discard them? | The connection methods have unsaved changes. Save the changes or discard them? | KDE System Settings: "The current page has unsaved changes.\nApply the changes or discard them?" (ModuleView.cpp, research §1.1), with Save for Apply (user 2026-12-12); Syncthing "You have unsaved changes." "Unsaved changes" is the term both use. |
| `pcLink.noAnswerSwitch` | Engram did not answer in time. The setting may have changed. | Engram did not answer in time. The setting may have been changed. | The no-answer pattern ("Engram did not answer in time. The … may have been …", TRD §4-8): the other six say "may have been <past participle>"; this one said "may have changed". |
| `peers.onlineEndpointError` | Link error | Connection error | The tab, its title and its states say "connection" (Settings › PC connection; Korean already "연결 오류") — Apple HIG Writing term list. |
| `peers.add` | Add a PC | Add PC | Research §3.2, as `pcLink.addPc`. |
| `peers.askedBy` | Asked by agent {id}… — its name: {name} | Requested by agent {id}… (its name: {name}) | Research §3.2 "Requested by" (matches the section title "Requests to confirm"). Order kept id first, name second, against the research proposal: the system-written id must come before the agent-chosen name (`peerUi.tsx` comment; daemon test `a_forged_agent_name_stays_inside_its_quotes_after_the_real_id`), and the name already arrives quoted, so no added quotes. Parentheses for the secondary part as in Syncthing 'Device "{name}" ({device} at {address})'. |
| `peers.askedByNoName` | Asked by agent {id}… | Requested by agent {id}… | Research §3.2. |
| `peers.askedBySystem` | Asked by Engram | Requested by Engram | Research §3.2. |
| `peers.kindAdd` | Add a PC | Add PC | Research §3.2, as `pcLink.addPc`. |
| `peers.kindRegenerateKey` | Make a new identity key | Make a new ID key | Research §3.2 — same term as `pcLink.newKey` (Apple HIG Writing: term list). |
| `peers.knockCount` | {count} tries | Attempts: {count} | Research §3.2 "attempts" (Syncthing "connection attempts"), written as "Attempts: {count}" instead of "{count} attempts": `t()` has no plural forms and a knock row exists from the first attempt, so "1 attempts" would show; the label form also matches "Last attempt: {when}" beside it. |
| `peers.regenerate` | Make a new identity key | Make a new ID key | Research §3.2, as `kindRegenerateKey`. |
| `peers.startFreshConfirm` | Starting fresh abandons the identity saved under the other machine and every pairing it has — the other PCs must pair with the new ID. | Starting fresh abandons the identity saved under the other machine and its trusted PC list. Every other PC must add this PC again with its new ID. | Drop "pair" (PRD R10; research §3.2 term note: Syncthing "must be added on the other side too"); "every pairing it has" said as what it is — the identity's trusted PC list (daemon `adopt_question`: "its ID and trusted list"). |
| `peers.regenerated` | This PC’s ID is now {id}. Remove the old ID on every other PC and pair again. | This PC’s ID is now {id}. Remove the old ID on every other PC and add this PC again. | Research §3.2 term note: "...and add this PC again" (Syncthing "added", not "paired"). |
| `peers.endpointError` | Link error: {error} | Connection error: {error} | As `onlineEndpointError`. |
| `peers.stateNotStarted` | The PC link has not started on the daemon. | PC connection has not started. | "daemon" is not a word the person sees anywhere else in the tab (GNOME HIG writing style: words familiar to the people using the app); "PC link" → "PC connection", the tab's own name (Apple HIG Writing). |
| `peers.stateKeyUnreadable` | This PC’s identity key cannot be read. A new key means pairing every PC again. | This PC’s ID key cannot be read. With a new key, every other PC must add this PC again. | Drop "pair" (PRD R10, research §3.2 term note); "identity key" → "ID key" as research does for `kindRegenerateKey` (one term with `pcLink.newKey`). |
| `peers.stateKeyTransient` | This PC’s identity key is not readable right now — Engram keeps trying. | This PC’s ID key cannot be read right now — Engram keeps trying. | "ID key" as `stateKeyUnreadable` (Apple HIG Writing: term list); "cannot be read" as the line above it. |
| `peers.stateListChangedOutside` | The trusted PC list was changed outside Engram — PC links stay off until you accept it. | The trusted PC list was changed outside Engram — connections to other PCs stay off until you accept it. | "PC links" → "connections to other PCs", the words of the master switch "Connect with other PCs" (Apple HIG Writing). |
| `peers.stateListCorrupt` | The trusted PC list is damaged — PC links stay off until you accept a new empty list. | The trusted PC list is damaged — connections to other PCs stay off until you accept a new empty list. | As `stateListChangedOutside`. |
| `peers.stateUnavailable` | The PC link is unavailable. | PC connection is unavailable. | "PC link" → "PC connection", the tab name (Apple HIG Writing). |
| `peers.stateOther` | PC link state: {word} | PC connection state: {word} | As `stateUnavailable`. |
| `approvals/text.rs` RegenerateKey (line ~629) | Approving gives this PC a new ID: every other PC must remove the old ID and pair with the new one. | Approving gives this PC a new ID: every other PC must remove the old ID and add this PC again. | Drop "pair" (PRD R10; research §3.2 term note); the same words as `peers.regenerated`. |
| `approvals/text.rs` RegenerateKey instead of adopting (~645) | Approving abandons the identity this account saved under another machine id, and every pairing it has: the other PCs must pair with the new ID. | Approving abandons the identity this account saved under another machine id and its trusted list: every other PC must add this PC again with its new ID. | As `peers.startFreshConfirm`. |
| `approvals/text.rs` `adopt_question` (~825) | Adopt makes it this PC's identity (its ID and trusted list). If that identity still runs on another PC, two PCs would share one ID — then choose Start fresh: a new ID that every other PC must pair with. | Adopt makes it this PC's identity (its ID and trusted list). If that identity still runs on another PC, two PCs would share one ID — then choose Start fresh: this PC gets a new ID, and every other PC must add it again. | Drop "pair" (PRD R10). |

## 2. English — checked against the conventions and kept

- **The no-answer lines** (`pcLink.noAnswer*`, added in U3a): all keep sentence 1 "Engram did not answer in time." — the app takes the blame, no "please" or "sorry" (W32-err; MS-please; Windows app writing style). Sentence 2 follows the user-approved pattern "The … may have been …": `noAnswerMethods` "The changes may have been saved.", `noAnswerName`, `noAnswerIgnore`, `noAnswerAnswer` ("Your answer may have been recorded."), `noAnswerNewKey` ("A new ID may have been made — check This PC.") keep their text; `noAnswerChange` "The change may or may not have been made — check the list." is the user-approved dialog line (PRD R18) and stays word for word; only `noAnswerSwitch` changed (table above).
- **The "<Verb>ing…" labels** (`pcLink.saving`, `adding`, `ignoring`, `retrying`, `cancelling`, `removing`, `allowing`, `denying`, `makingNewKey`, `adopting`, `accepting`, `startingFresh`, `savingChanges`): each is the gerund of its button's verb (Save, Add, Ignore, Try again → Retrying, Cancel, Remove, Allow, Deny, Make a new key, Adopt, Accept, Start fresh) and ends with the one-character ellipsis U+2026 (W32-text: a label for a task in progress ends with an ellipsis; "Printing your pictures..."). Sentence-style capitalization (MS-cap). Kept.
- **The leave prompt title** "Save changes?" and buttons [Save] [Discard] [Cancel] (user 2026-12-12; KDE three buttons) — kept; only the body moved to "unsaved changes".
- **Every other key** in research §3.2 marked "keep" stays as it is; the reasons there still hold.

## 3. Korean — tone

**Decision:** 합니다체 for statements ("~습니다." with a period), "~세요" for instructions, "~하시겠습니까?" for confirmation questions, "~하는 중…" for waiting labels, and short noun or "~기" forms for buttons (저장, 버리기, 취소, 추가, 넘겨받기).

**Basis:**
- The app: `ko.ts` as a whole speaks 합니다체 — about 106 "~니다" endings against 27 "~요" endings, 22 "~세요" instructions; this tab's own confirmations already said "제거하시겠습니까?" and "만드시겠습니까?". The one 해요체 pair in the tab (`leaveTitle` "저장할까요?", `leaveBody` "버릴까요?") moves to the tab's form.
- Microsoft (Windows) Korean: MS-ko §2.1.2 asks for "~세요" instead of "~십시오"; its examples translate "Do you want to continue?" as "계속하시겠습니까?" and "Do you want to remove all files…?" as "…제거하시겠습니까?"; errors are "~니다" sentences with a period (§5.4.2); an operation in progress is "…하는 중…" (§4.1.12).
- GNOME Korean is mixed: GNOME Files uses both "…완전히 삭제할까요?" and "…완전히 삭제하시겠습니까?", GNOME Text Editor "바뀐 내용을 저장합니까?"; its button word "버리기" matches `pcLink.discard`. No single GNOME form to follow, so the Windows form, which is also the app's majority, wins.
- macOS Korean: not read in this session (unverified); not used as a basis.
- "해요체" (Toss-style) was not chosen: it would mean rewriting the whole `ko.ts`, not this tab, and the brief asks for the majority tone.

**Terms aligned in Korean** (Apple HIG Writing: one term per thing): "이 PC" for the local PC (the section was "현재 PC"); "해당 PC" for the PC a dialog or row is about; "신원" for identity and "기기" for machine, as the daemon's Korean question text already says; "넘겨받기" for Adopt, as the same daemon text; "메일" for mail.

**Particles (ADR-0509):** no new particle is attached to a `{word}` token; the listing test still names only `pcLink.nameHint` and `pcLink.removeTitle`. `peers.regenerated` keeps "{id}입니다" for that reason.

## 4. Korean — changed strings

| Key | Old | New | Basis |
|---|---|---|---|
| `pcLink.switchLine` | 내 다른 PC와 우편과 에이전트 목록을 주고받습니다 | 내 다른 PC와 메일과 에이전트 목록을 주고받습니다 | "우편" → "메일": MS-ko 2.1.3 term list ("E-mail address" → "메일 주소"); `peers.origin` already says 메일. |
| `pcLink.thisPc` | 현재 PC | 이 PC | The section name follows the body text, which says "이 PC" everywhere (이 PC의 ID, 이 PC가 다시 연결됩니다); "현재 PC" was a second term for the same thing (Apple HIG Writing: term list). |
| `pcLink.addPc` | 다른 PC 추가 | PC 추가 | Follows en "Add PC"; same as `peers.add` (PC 추가). |
| `pcLink.stateRequested` | 연결 요청됨 · 상대 수락 대기 | 상대 PC에서 이 PC를 추가하기를 기다리는 중 | Follows en O24; a "~하는 중" status phrase (MS-ko 4.1.12: a gerund for an ongoing operation → "…하는 중"). |
| `pcLink.lastConnected` | 최근 연결: {when} | 마지막 연결: {when} | "최근" → "마지막", parallel to `knockLast` "마지막 시도"; en says "Last". |
| `pcLink.nearbyOff` | 같은 네트워크를 켜면 근처 PC를 찾습니다 | 「같은 네트워크」를 켜면 근처 PC를 찾습니다. | Follows en: the method name in 「」 as `turnOnHint` does; a full "~니다" sentence ends with a period (MS-ko 4.1.10). |
| `pcLink.nearbyNone` | 아직 근처에서 찾은 PC가 없습니다. | 근처에서 찾은 PC가 없습니다. | Follows en (no "yet"). |
| `pcLink.helperDefault` | 기본 (n0) | 기본값 (n0) | "기본" → "기본값" for a default value (GNOME Files ko.po: "기본값으로 본문 검색을 사용할지 여부", "기본값을 토글"). |
| `pcLink.descLan` | 같은 공유기 안의 PC를 찾고, 이 PC 이름을 같은 네트워크에 알립니다. 서버를 거치지 않습니다. | 같은 네트워크의 PC를 찾습니다. 이 PC의 이름, ID, 로컬 네트워크 주소를 네트워크의 모든 기기에 알립니다. 서버를 거치지 않습니다. | Follows en O23. |
| `pcLink.descRelay` | 공유기가 있어도 어디서나 ID만으로 연결합니다. 릴레이 운영자는 ID와 IP를 알지만 내용은 못 봅니다. 직접 띄운 서버 주소로 바꿀 수 있습니다. | 공유기 뒤에 있어도 어디서나 ID만으로 연결합니다. 릴레이 운영자는 ID와 IP를 볼 수 있지만 내용은 볼 수 없습니다. 직접 운영하는 서버로 바꿀 수 있습니다. | "못 봅니다" (spoken) → "볼 수 없습니다"; "직접 띄운 서버" (jargon) → "직접 운영하는 서버" (MS-ko 2.1.2: plain words, not stiff or slangy). |
| `pcLink.descLookup` | 켜면 이 PC의 ID와 IP를 조회 서버에 등록합니다. 상대가 다른 릴레이를 쓸 때도 찾을 수 있게 됩니다. | 켜면 이 PC의 ID와 IP를 조회 서버에 등록합니다. 다른 릴레이를 쓰는 PC도 이 PC를 찾을 수 있습니다. | Said as the effect for the other PC, as en ("so PCs on other relays can find it too"); the old second sentence had no subject. |
| `pcLink.idHint` | 상대 PC의 설정 › PC 연결 › 현재 PC에서 ID를 복사해 붙여 넣으세요 | 상대 PC의 설정 › PC 연결 › 이 PC에서 ID를 복사해 여기에 붙여 넣으세요. | Follows en; "현재 PC" → "이 PC" (section name); "여기에"; period (MS-ko 4.1.10). |
| `pcLink.badId` | 올바른 ID가 아닙니다 | 올바른 ID가 아닙니다. | Error lines end with a period in "~니다" style (MS-ko 5.4.2). |
| `pcLink.ownId` | 현재 PC의 ID입니다 | 이 PC의 ID입니다. | As `badId`; "현재 PC" → "이 PC". |
| `pcLink.alreadyAdded` | 이미 추가된 PC입니다 | 이미 추가된 PC의 ID입니다. | Follows en ("A PC with that ID is already added."); period (MS-ko 5.4.2). |
| `pcLink.noResponse` | 응답이 없습니다. 상대 PC가 켜져 있는지, ID가 맞는지 확인하세요. | 상대 PC에 연결하지 못했습니다. 상대 PC가 켜져 있는지, ID가 맞는지 확인하세요. | Follows en; "응답이 없습니다" → "연결하지 못했습니다" (en "Could not reach"). |
| `pcLink.removeNotSaved` | 제거를 저장하지 못했습니다. 다시 시작하면 이 PC가 돌아옵니다. | 제거를 저장하지 못했습니다. 데몬을 다시 시작하면 해당 PC가 목록에 다시 나타납니다. | Follows en; "해당 PC" for the PC the dialog is about, so "이 PC" keeps meaning the local PC. |
| `pcLink.staysListed` | 이 PC는 목록에 남아 있습니다. | 해당 PC는 목록에 남아 있습니다. | As `removeNotSaved`. |
| `pcLink.alreadyRemoved` | 이 PC는 이미 제거되었습니다. | 해당 PC는 이미 제거되었습니다. | As `removeNotSaved`. |
| `pcLink.noEntry` | 이 PC를 추가했지만 이 창에서는 취소할 수 없습니다. 추가할 생각이 아니었다면 목록에서 제거하세요. | 해당 PC는 추가되었지만 이 창에서는 취소할 수 없습니다. 추가하려던 것이 아니라면 목록에서 제거하세요. | As `removeNotSaved`; "추가할 생각이 아니었다면" → "추가하려던 것이 아니라면" (shorter). |
| `pcLink.leaveTitle` | 변경 내용을 저장할까요? | 변경 내용을 저장하시겠습니까? | Confirmation question in "~하시겠습니까?" (MS-ko 2.1: "Do you want to continue?" → "계속하시겠습니까?", "…제거하시겠습니까?"), the same form as this tab's `removeTitle` and `newKeyTitle`. |
| `pcLink.leaveBody` | 연결 방법에 저장하지 않은 변경 내용이 있습니다. 저장하거나 버릴까요? | 연결 방법에 저장하지 않은 변경 내용이 있습니다. 저장하거나 버리시겠습니까? | As `leaveTitle`; the existing word "변경 내용" kept (no source read for 변경 내용 vs 바뀐 내용 — GNOME Text Editor says "바뀐 내용"). |
| `pcLink.readFailedStale` | 최신 상태를 읽지 못했습니다. 여기 보이는 내용이 지난 것일 수 있습니다. | 최신 상태를 읽지 못했습니다. 여기 표시된 내용이 최신이 아닐 수 있습니다. | "지난 것일 수 있습니다" → "최신이 아닐 수 있습니다" (en "out of date"). |
| `pcLink.adopting` | 가져오는 중… | 넘겨받는 중… | Adopt is "넘겨받기" in the daemon's own Korean question ("넘겨받으면 그 신원이…", "신원을 넘겨받을까요?") shown in the same popup as the button — one term (Apple HIG Writing). |
| `pcLink.noAnswerChange` | Engram이 제때 응답하지 않았습니다. 변경되었을 수도 있고 아닐 수도 있습니다 — 목록을 확인하세요. | Engram이 제때 응답하지 않았습니다. 변경되었을 수도 있고 그렇지 않을 수도 있습니다 — 목록을 확인하세요. | "아닐 수도 있습니다" → "그렇지 않을 수도 있습니다" (complete clause). |
| `pcLink.noAnswerIgnore` | Engram이 제때 응답하지 않았습니다. 이 PC가 무시되었을 수 있습니다. | Engram이 제때 응답하지 않았습니다. 해당 PC가 무시되었을 수 있습니다. | "이 PC" → "해당 PC" (the knock row's PC, not the local one). |
| `pcLink.noAnswerAnswer` | Engram이 제때 응답하지 않았습니다. 응답이 기록되었을 수 있습니다. | Engram이 제때 응답하지 않았습니다. 답변이 기록되었을 수 있습니다. | "응답" → "답변": sentence 1 already says 응답 for Engram's reply; "your answer" is the person's 답변. |
| `pcLink.noAnswerNewKey` | Engram이 제때 응답하지 않았습니다. 새 ID가 만들어졌을 수 있습니다 — 현재 PC를 확인하세요. | Engram이 제때 응답하지 않았습니다. 새 ID가 만들어졌을 수 있습니다 — 「이 PC」를 확인하세요. | The section name in 「」 as other labels quoted in running text; "이 PC". |
| `pcLink.ignoreGone` | 그 PC는 더 이상 목록에 없습니다. | 해당 PC는 더 이상 목록에 없습니다. | "그 PC" → "해당 PC", one word for "the PC in question" across the tab. |
| `peers.onlineOnline` | 연결됨 | 온라인 | "연결됨" → "온라인", the pair of `onlineOffline` "오프라인" (en Online / Offline; MS-ko term list "Online store" → "온라인 스토어"). |
| `peers.onlineDuplicateIdentity` | 중복 ID | 신원 중복 | Identity is "신원" in the daemon's Korean text and in `startFreshConfirm`; "ID" is the PC ID (en keeps the two apart). |
| `peers.editAddress` | 주소 변경 | 주소 편집 | "주소 변경" → "주소 편집", the same verb as `pcLink.edit` "편집" (en "Edit address"). |
| `peers.askedBy` | 에이전트 {id}…의 요청 — 이름: {name} | 에이전트 {id}…의 요청 (이름: {name}) | Follows en (requested by; name in parentheses after the id). |
| `peers.askedBySystem` | Engram의 질문 | Engram의 요청 | Follows en "Requested by Engram" (요청, not 질문). |
| `peers.origin` | {pc}에서 온 메일 다음 | {pc}에서 메일을 받은 뒤 | "…에서 온 메일 다음" (word order of the English) → "…에서 메일을 받은 뒤" (MS-ko: avoid literal translation). |
| `peers.kindAdopt` | 다른 기계에서 찾은 이 계정의 ID 쓰기 | 다른 기기에서 찾은 이 계정의 신원 넘겨받기 | "기계" → "기기" and "ID" → "신원", as the daemon's Korean text ("기기 ID", "신원"); adopt = "넘겨받기". |
| `peers.denyAndStop` | 거부 및 다시 묻지 않음 | 거부하고 다시 묻지 않기 | "거부 및 다시 묻지 않음" (noun list) → "거부하고 다시 묻지 않기" — an action label in the same "~기" form as the other buttons (넘겨받기, 받아들이기). |
| `peers.notThisRun` | 이번 실행 동안은 안 함 | 이번 실행에서는 묻지 않기 | The daemon's own button for the same choice in the popup already says "이번 실행에서는 묻지 않기" (`approvals/text.rs`); one label for one choice (Apple HIG Writing), in the "~기" button form. |
| `peers.adopt` | 가져오기 | 넘겨받기 | As `pcLink.adopting`. |
| `peers.knockCount` | {count}번 시도 | 시도 횟수: {count} | Follows en "Attempts: {count}". |
| `peers.startFreshConfirm` | 새로 시작하면 다른 기계에 저장된 신원과 그 연결을 모두 버립니다 — 다른 PC들이 새 ID와 다시 연결해야 합니다. | 새로 시작하면 다른 기기에 저장된 신원과 그 신뢰 PC 목록을 버립니다. 다른 모든 PC에서 새 ID로 이 PC를 다시 추가해야 합니다. | Follows en; "기계" → "기기"; "다시 연결" → "다시 추가" (en "add again"). |
| `peers.confirmAgain` | 한 번 더 눌러 확인 | 확인하려면 한 번 더 누르세요 | An instruction ends in "~세요" (MS-ko 2.1.2: 세요 instead of 십시오); the old text was a noun phrase. |
| `peers.regenerated` | 이 PC의 ID는 이제 {id}입니다. 다른 모든 PC에서 옛 ID를 지우고 다시 연결하세요. | 이 PC의 ID는 이제 {id}입니다. 다른 모든 PC에서 옛 ID를 지우고 이 PC를 다시 추가하세요. | Follows en ("add this PC again"). "{id}입니다" kept: a particle attached to a value would add a key to the ADR-0509 listing test. |
| `peers.networkMoved` | 적용됨 — 요청 뒤에 바뀐 설정을 요청 값으로 덮었습니다: {fields} | 적용됨 — 요청 이후 바뀐 설정을 요청한 값으로 바꿨습니다: {fields} | "덮었습니다" → "바꿨습니다" (plain verb; en "were replaced"). |
| `peers.stateNotStarted` | 데몬에서 PC 연결이 시작되지 않았습니다. | PC 연결이 시작되지 않았습니다. | Follows en (no "daemon"). |
| `peers.stateKeyUnreadable` | 이 PC의 ID 키를 읽을 수 없습니다. 새 키를 만들면 모든 PC를 다시 연결해야 합니다. | 이 PC의 ID 키를 읽을 수 없습니다. 새 키를 만들면 다른 모든 PC에서 이 PC를 다시 추가해야 합니다. | Follows en. |
| `peers.stateAdoptOrFresh` | 이 계정의 ID를 다른 기계에서 찾았습니다 — 아래 요청에 답하세요. | 이 계정의 신원을 다른 기기에서 찾았습니다 — 아래 요청에 답하세요. | "ID" → "신원", "기계" → "기기" (daemon Korean terms). |
| `peers.stateIdentityInUse` | 이 PC와 계정의 다른 Engram이 이 ID를 쓰고 있습니다. | 이 PC의 같은 계정에서 실행 중인 다른 Engram이 이 신원을 쓰고 있습니다. | "이 PC와 계정의 다른 Engram" (literal) → "이 PC의 같은 계정에서 실행 중인 다른 Engram"; "신원". |
| `peers.stateListChangedOutside` | 신뢰 PC 목록이 Engram 밖에서 바뀌었습니다 — 받아들일 때까지 PC 연결은 꺼져 있습니다. | 신뢰 PC 목록이 Engram 밖에서 바뀌었습니다 — 받아들일 때까지 다른 PC와의 연결은 꺼져 있습니다. | Follows en ("connections to other PCs"). |
| `peers.stateListCorrupt` | 신뢰 PC 목록이 손상되었습니다 — 빈 목록을 받아들일 때까지 PC 연결은 꺼져 있습니다. | 신뢰 PC 목록이 손상되었습니다 — 빈 목록을 받아들일 때까지 다른 PC와의 연결은 꺼져 있습니다. | As `stateListChangedOutside`. |
| `peers.stateUnavailable` | PC 연결을 쓸 수 없습니다. | PC 연결을 사용할 수 없습니다. | "쓸 수 없습니다" → "사용할 수 없습니다" (GNOME Files ko.po: "…사용할 수 없습니다." for "cannot be used"; MS-ko examples use the same form). |


## 4a. Korean — daemon question text (`crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs`)

The approval popup and the request rows show this text as the daemon writes it, so it follows the same tone (§3) and terms as `ko.ts`. The ADR-0509 particle calls (`quote_then`, `particle`, `ko::particle`) are untouched; no new value is followed by a particle. English lines with "pair" are in §1. "데몬" stays where the text means the daemon restarting: the app already uses 데몬 in its connection notices (`ko.ts` connection section). Left as they were: field labels, "켬" / "끔", the agent heading "에이전트 {who}에서 …도록 허용하시겠습니까?" (its particle and stem logic is ADR-0509 territory), and the other notes, which already read naturally.

| Site | Old | New | Basis |
|---|---|---|---|
| `agent_line` (2 lines) | 에이전트(id {prefix}…)가 요청합니다. … | 에이전트(ID {prefix}…)가 요청합니다. … | Korean UI writes "ID" everywhere (ko.ts `pcLink.id`). |
| `agent_line` origin |  PC {}에서 온 우편 다음의 요청입니다. |  PC {}에서 메일을 받은 뒤의 요청입니다. | As ko.ts `peers.origin`: "메일" (MS-ko term list), no English word order. |
| Add: knocked note | 참고: 그 PC는 신뢰 목록에 없을 때 이 PC에 연결을 시도했습니다. | 참고: 해당 PC는 신뢰 목록에 없을 때 이 PC에 연결을 시도했습니다. | "해당 PC" for the PC in question, as ko.ts. |
| Add: allows | 승인하면 이 PC의 신뢰 목록에 추가됩니다: 그 PC가 이 PC에 연결해 이 PC의 에이전트에게 우편을 보낼 수 있습니다. | 승인하면 이 PC의 신뢰 목록에 추가됩니다: 해당 PC가 이 PC에 연결하고 이 PC의 에이전트에게 메일을 보낼 수 있습니다. | "해당 PC", "메일". |
| SetNetwork: allows | … 연결 방법·포트·서버를 바꾸면 피어 링크가 다시 시작됩니다. 릴레이 서버와 주소 조회 서버는 이 PC의 ID와 공인 주소를 봅니다. | … 연결 방법·포트·서버를 바꾸면 다른 PC와의 연결이 다시 시작됩니다. 릴레이 서버와 주소 조회 서버는 이 PC의 ID와 공인 주소를 알 수 있습니다. | "피어 링크" (internal term) → "다른 PC와의 연결", the words of the switch "다른 PC와 연결" (as en "connections to other PCs"); "…를 봅니다" (literal "see") → "알 수 있습니다". |
| Enable: allows | … 그중 릴레이 서버와 주소 조회 서버는 이 PC의 ID와 공인 주소를 봅니다. | … 그중 릴레이 서버와 주소 조회 서버는 이 PC의 ID와 공인 주소를 알 수 있습니다. | As above. |
| RegenerateKey: allows | 승인하면 이 PC의 ID가 바뀝니다: 다른 PC마다 옛 ID를 지우고 새 ID와 다시 짝지어야 합니다. | 승인하면 이 PC의 ID가 바뀝니다: 다른 모든 PC에서 옛 ID를 지우고 이 PC를 다시 추가해야 합니다. | No "pair" (짝짓기) — "add again", as the English line and ko.ts `peers.regenerated`. |
| RegenerateKey instead of adopting: allows | 승인하면 이 계정이 다른 기기 ID로 저장해 둔 신원과 그 짝지음을 모두 버립니다: 다른 PC들이 새 ID와 다시 짝지어야 합니다. | 승인하면 이 계정이 다른 기기 ID로 저장해 둔 신원과 그 신뢰 목록을 버립니다: 다른 모든 PC에서 새 ID로 이 PC를 다시 추가해야 합니다. | As the English line and ko.ts `peers.startFreshConfirm`. |
| Rename: allows | 승인하면 그 PC에 우편을 보낼 때 쓰는 이름이 바뀝니다: … | 승인하면 해당 PC에 메일을 보낼 때 쓰는 이름이 바뀝니다: … | "해당 PC", "메일". |
| change question: stop line | 「거부 및 다시 묻지 않음」은 데몬을 다시 시작할 때까지 유지됩니다. | 「거부하고 다시 묻지 않기」는 데몬을 다시 시작할 때까지 유지됩니다. | Names the button by its new label (below); topic particle follows the label (기 → 는). |
| change question: `deny_and_stop` button | 거부 및 다시 묻지 않음 | 거부하고 다시 묻지 않기 | Same label as ko.ts `peers.denyAndStop` ("~기" button form). |
| accept-list: allows (changed outside) | 받아들이면 지금 이 목록 그대로 피어 링크가 켜집니다. 받아들이기 전에는 피어 링크가 꺼져 있습니다. | 받아들이면 지금 목록 그대로 다른 PC와의 연결이 켜집니다. 받아들이기 전에는 다른 PC와의 연결이 꺼져 있습니다. | "피어 링크" → "다른 PC와의 연결", as ko.ts `peers.stateListChangedOutside`. |
| accept-list: allows (not started) | 받아들이면 지금 이 목록 그대로 유지됩니다. 「다른 PC와 연결」과 연결 방법을 켜기 전에는 피어 링크가 꺼져 있습니다. | 받아들이면 지금 목록이 그대로 유지됩니다. 「다른 PC와 연결」과 연결 방법을 켜기 전에는 다른 PC와의 연결이 꺼져 있습니다. | As above; subject marked ("목록이"). |
| accept-list: allows (corrupt) | 받아들이면 빈 목록과 기본 네트워크 설정으로 시작합니다(손상된 파일은 따로 보관). 「다른 PC와 연결」과 …피어 링크가 꺼져 있습니다. | 받아들이면 빈 목록과 기본 네트워크 설정으로 시작합니다(손상된 파일은 따로 보관됩니다). 「다른 PC와 연결」과 …다른 PC와의 연결이 꺼져 있습니다. | As above; the parenthesis as a full clause. |
| accept-list: title | Engram — 신뢰 목록을 받아들일까요? | Engram — 신뢰 목록을 받아들이시겠습니까? | Confirmation in "~하시겠습니까?" (MS-ko §2.1), as the change question heading "…허용하시겠습니까?" and ko.ts `removeTitle` / `newKeyTitle` / `leaveTitle`. |
| adopt question: explain | … 그럴 땐 새로 시작을 고르세요: 다른 PC들이 새 ID와 다시 짝지어야 합니다. | … 그럴 때는 「새로 시작」을 고르세요: 이 PC가 새 ID를 받고, 다른 모든 PC에서 이 PC를 다시 추가해야 합니다. | No "pair"; the button name in 「」 as other quoted labels; "땐" (spoken contraction) → "때는". |
| adopt question: title | Engram — 이 PC의 신원을 넘겨받을까요? | Engram — 이 PC의 신원을 넘겨받으시겠습니까? | As the accept-list title. |
| adopt question: heading | 이 Windows 계정에 다른 기기 ID로 저장된 피어 신원이 있습니다 | 이 Windows 계정에 다른 기기 ID로 저장된 신원이 있습니다 | "피어" is an internal word; "신원" alone is the term in ko.ts. |

## 4b. Review round (U7 code review) — final wording

Each item was checked against the code before changing. Where a row here and an earlier table disagree, this row is the final text.

| Item | Key / site | Before | After | Verdict and basis |
|---|---|---|---|---|
| A1 | `peers.startedFresh` (new key, en + ko); `peerUi.tsx` notice kind `fresh` | — (Start fresh showed `peers.regenerated`: "Remove the old ID on every other PC and add this PC again.") | This PC’s ID is now {id}. Add the PCs you want to connect to here, then add this PC’s new ID on each of them. / 이 PC의 ID는 이제 {id}입니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 이 PC의 새 ID를 추가하세요. | Accepted, verified: `PeerStore::start_fresh` → `install_new_key(false)` writes a new key only; test `starting_fresh_instead_of_adopting_leaves_the_other_machines_files_alone` shows an empty peer list and the other machine’s key and list unchanged; the approve answer carries `id` for both `Applied::Fresh` and `Applied::Regenerated` (`commands.rs` `new_id`), so the answer alone cannot tell them apart. Which notice shows is decided by what the person pressed — see the decision below (re-review). |
| A2 | `peers.startFreshConfirm` | Starting fresh abandons the identity saved under the other machine and its trusted PC list. Every other PC must add this PC again with its new ID. | Starting fresh gives this PC a new ID and an empty trusted PC list. The identity saved under the other machine stays as it is. Then add the PCs you want here, and this PC’s new ID on each of them. | Accepted, verified as A1 ("abandons" was wrong: the saved files stay). |
| A2 | `peers.startFreshConfirm` (ko) | 새로 시작하면 다른 기기에 저장된 신원과 그 신뢰 PC 목록을 버립니다. … | 새로 시작하면 이 PC에 새 ID와 빈 신뢰 PC 목록이 생깁니다. 다른 기기 ID로 저장된 신원은 그대로 남습니다. 그런 다음 연결할 PC를 여기에서 추가하고, 각 PC에서도 이 PC의 새 ID를 추가하세요. | As above. |
| A2 | `text.rs` RegenerateKey instead of adopting (en) | Approving abandons the identity this account saved under another machine id and its trusted list: every other PC must add this PC again with its new ID. | Approving gives this PC a new ID and an empty trusted list; the identity this account saved under another machine id stays as it is. Then add the other PCs here, and this PC's new ID on each of them. | As above (`approvals.rs` `apply`: this request is answered with `start_fresh`). |
| A2 | `text.rs` same (ko) | 승인하면 이 계정이 다른 기기 ID로 저장해 둔 신원과 그 신뢰 목록을 버립니다: … | 승인하면 이 PC에 새 ID와 빈 신뢰 목록이 생깁니다. 이 계정이 다른 기기 ID로 저장해 둔 신원은 그대로 남습니다. 그런 다음 연결할 PC를 여기에서 추가하고, 각 PC에서도 이 PC의 새 ID를 추가하세요. | As above. |
| A2 | `text.rs` `adopt_question` explain (en) | … then choose Start fresh: this PC gets a new ID, and every other PC must add it again. | … then choose Start fresh: this PC gets a new ID and an empty trusted list, the saved identity stays as it is, and you add the other PCs here and this PC's new ID on each of them. | As above. |
| A2 | `text.rs` `adopt_question` explain (ko) | … 이 PC가 새 ID를 받고, 다른 모든 PC에서 이 PC를 다시 추가해야 합니다. | … 이 PC에 새 ID와 빈 신뢰 목록이 생기고 저장된 신원은 그대로 남습니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 이 PC의 새 ID를 추가하세요. | As above. |
| A3 | `pcLink.removeNotSaved` | Could not save the removal. The PC will be listed again after the daemon restarts. | Could not save the removal. The PC may be listed again after the daemon restarts. | Accepted, verified: `PeerStore::remove` keeps the revocation in memory, and the daemon’s own answer says "listed again after a restart unless a later save succeeds" (`commands.rs` `peer.remove`), so "may". |
| A3 | `pcLink.removeNotSaved` (ko) | 제거를 저장하지 못했습니다. 데몬을 다시 시작하면 해당 PC가 목록에 다시 나타납니다. | 제거를 저장하지 못했습니다. 데몬이 다시 시작되면 해당 PC가 목록에 다시 나타날 수 있습니다. | As above. |
| A4 | `pcLink.noResponse` | Could not reach the other PC. Check that it is turned on and the ID is correct. | Could not connect to the other PC. Check that it is turned on and the ID is correct. | Accepted, verified: the line shows when the connect wait ends without a connected link (`AddPcDialog.tsx` `connecting` → `noResponse` after `CONNECT_WAIT_MS`), which also covers a PC that answered and was refused (e.g. a version mismatch) — "reach" claims more than the app knows. The Korean already said "연결하지 못했습니다". |
| A5 | `pcLink.newKeyLine` | The ID changes and every PC must reconnect. | The ID changes, and every other PC must add this PC again. | Accepted, verified: a regenerated key requires the others to remove the old ID and add the new one (`commands.rs` `applied_message`, `Applied::Regenerated`); "reconnect" undersold it. |
| A5 | `pcLink.newKeyLine` (ko) | ID가 바뀌어 모든 PC와 다시 연결해야 합니다. | ID가 바뀌면 다른 모든 PC에서 이 PC를 다시 추가해야 합니다. | As above. |
| A6 | `text.rs` SetNetwork allows (en) | … restarts the peer link. … | … restarts the connections to other PCs. … | Accepted: the UI term is "connections to other PCs" (en `peers.stateListChangedOutside`); "peer link" is internal. |
| A6 | `text.rs` accept-list allows, changed outside (en) | Accepting turns peer links on with this list as it is now. Peer links stay off until it is accepted. | Accepting turns on connections to other PCs, with this list as it is now. They stay off until it is accepted. | As above; `approvals/tests.rs` positive and negative checks moved to "turns on connections to other PCs" (both kinds kept, none weakened). |
| A6 | `text.rs` accept-list allows, not started / corrupt (en, 2 lines) | … Peer links stay off until “Connect with other PCs” and a connection method are turned on. | … Connections to other PCs stay off until “Connect with other PCs” and a connection method are turned on. | As above. |
| A6 | `text.rs` adopt question heading (en) | This Windows account has a peer identity saved under another machine id | This Windows account has an identity saved under another machine id | As above ("identity", as en.ts). |
| W1 | `peers.confirmAgain` (ko) | 확인하려면 한 번 더 누르세요 | 한 번 더 눌러 확인 | Accepted: it is the armed label of the two-step button (`peerUi.tsx` `ConfirmBtn`), so a short label, not an instruction sentence. |
| W2 | `pcLink.switchLine` (ko) | 내 다른 PC와 메일과 에이전트 목록을 주고받습니다 | 메일과 에이전트 목록을 내 다른 PC와 주고받습니다 | Accepted: the old order stacked two "와" phrases. |
| W2 | `peers.networkMoved` (ko) | …요청한 값으로 바꿨습니다: {fields} | …요청한 값으로 덮어썼습니다: {fields} | Accepted: says the request’s values replaced newer ones (en "were replaced"). |
| W3 | `peers.kindAdopt` (ko) | 다른 기기에서 찾은 이 계정의 신원 넘겨받기 | 다른 기기 ID로 저장된 이 계정의 신원 넘겨받기 | Accepted, verified: the key is found in this PC’s state folder under another machine ID (`store.rs` `other_machines`, `key_path_for(machine)`), not on another PC. |
| W3 | `peers.stateAdoptOrFresh` (ko) | 이 계정의 신원을 다른 기기에서 찾았습니다 — 아래 요청에 답하세요. | 이 계정에 다른 기기 ID로 저장된 신원이 있습니다. 아래 요청에 답하세요. | As above. |
| W4 | `pcLink.leaveBody` | The connection methods have unsaved changes. Save the changes or discard them? | You have unsaved changes to the connection methods. | Accepted: Win32 UX guide, Text — "Eliminate redundancy … eliminate duplicate words and statements, both within and across controls" (read); the second sentence repeated the title "Save changes?" and the buttons. Syncthing "You have unsaved changes." |
| W4 | `pcLink.leaveBody` (ko) | 연결 방법에 저장하지 않은 변경 내용이 있습니다. 저장하거나 버리시겠습니까? | 연결 방법에 저장하지 않은 변경 내용이 있습니다. | As above. Kept "변경 내용" (not the suggested "변경 사항") so the body uses the title’s word ("변경 내용을 저장하시겠습니까?"). |
| W5 | `peers.askedBy` | Requested by agent {id}… (its name: {name}) | Requested by agent {id}… (name: {name}) | Accepted: shorter label form; the Korean already read "(이름: {name})". |
| W6 | `pcLink.descRelay` (ko) | 공유기 뒤에 있어도 어디서나 ID만으로 연결합니다. … | ID만으로 어디서나 연결합니다. 공유기를 사용하는 PC도 연결할 수 있습니다. … | Accepted: "공유기 뒤에" is a calque of "behind a router"; meaning kept (en "even behind a router"). |
| W7 | `pcLink.descLan` | Finds PCs on the same network. This PC’s name, ID and local network addresses are announced to every device on the network. No server is used. | Finds PCs on the same network. Engram announces this PC’s name, ID and local network addresses to every device on the local network. No server is used. | Accepted in part. O23’s text is research §3.1’s proposal adopted by PRD R10 — not a sentence the user dictated (no user wording recorded for O23). Changed: active voice with the app as the actor, and "local network" for the scope. Kept: "Finds PCs…" and "No server is used." (the method’s two effects as in the other descriptions) and "to every device" (research §3.1). |
| W7 | `pcLink.descLan` (ko) | 같은 네트워크의 PC를 찾습니다. 이 PC의 이름, ID, 로컬 네트워크 주소를 네트워크의 모든 기기에 알립니다. … | 같은 네트워크의 PC를 찾습니다. Engram이 이 PC의 이름, ID, 로컬 네트워크 주소를 로컬 네트워크의 모든 기기에 알립니다. … | As above. |
| W8 | `text.rs` Rename allows (ko) | 승인하면 해당 PC에 메일을 보낼 때 쓰는 이름이 바뀝니다: name@{old_bare}{} 쓴 주소는 더 이상 닿지 않습니다. | 승인하면 해당 PC에 메일을 보낼 때 쓰는 이름이 바뀝니다. 이후에는 name@{old_bare}{} 적은 주소로 메일을 보낼 수 없습니다. | Accepted: says what the person can no longer do; the `particle(&old_bare, Particle::Direction)` call is unchanged. |
| A1 (re-review) | `peers.newId` (new key, en + ko); `peerUi.tsx` notice kind `newId` | — (an approved agent new-key request showed `peers.regenerated`) | This PC’s ID is now {id}. Each PC you want to connect to must add this new ID. / 이 PC의 ID는 이제 {id}입니다. 연결할 PC마다 이 새 ID를 추가해야 합니다. | Main's decision (below): for an approved agent request the daemon picks a regenerated key or a fresh identity at approval, so the line must hold for both — it names only the step common to both. |

**Decision — which notice a new ID gets (main, after Codex re-review).** The notice is picked only from what the person pressed, never from the peer state (a second window can still see `adopt_or_fresh` after an Adopt elsewhere; the first fix read the state and was removed): the tab's own [Make a new ID key…] (`peers.regenerateKey`) → `peers.regenerated`; an approve sent with `startFresh` ([Start fresh] on the adopt question) → `peers.startedFresh`; any other approve whose answer carries an ID — an agent's new-key request — → `peers.newId`. Tests in `peerUi.test.tsx` render each path and compare the whole line with the grouped ID.

**Out of U7 (main, tracked as T-221):** the daemon writes an agent new-key request's question text when the request is asked, while the operation is chosen from the state at approval, so the text can describe the other operation if the state changed in between. Pre-existing; no change here.

**Kept, with a known imprecision (main):** `pcLink.stateRequested` "Waiting for the other PC to add this PC" (O24, TRD M12). Main's review notes a rare fallback (the version frame lost) where a row shows this state although the other PC may already have added this one — not re-checked here; the wording stays for the common case.

## 5. Kept on purpose

- **App-wide English habits** — spaced em dash " — " (71 in `en.ts`, none unspaced), no contractions ("did not", "cannot"; 43 against 1), no serial comma. Microsoft's guide prefers contractions and the Win32 text guide the serial comma, but changing them only in this tab would make the tab unlike the rest of the app; that is an app-wide pass, not U7.
- **`peers.denyAndStop`** "Deny & don't ask again" — no source read for "&" in a button label (the Microsoft ampersand page did not load); left as is.
- **`pcLink.cancelling`** "Cancelling…" — US "Canceling" not checked against the Microsoft word list (page not found); both spellings are standard.
- **`peers.kindAdopt`** "Use this account’s identity found under another machine" — flagged hard to read in research, but no convention found for it.
- **LLM-facing daemon text** with "pair" (`commands.rs` peer answers, e.g. "every other PC must pair again") — not UI; outside U7.
- **`peers.loading` / `peers.readFailed`** "읽는 중" / "읽지 못했습니다" — GNOME Files says "Loading…" → "읽는 중…", so kept.

## 6. Gaps

- macOS Korean and Windows 11 Korean UI strings were not read in the original; the Windows side rests on the Microsoft Korean style guide.
- The Microsoft Style Guide pages for "ampersand" and "cancel" were not reachable at the URLs tried.
- Fetched pages and `.po` files were treated as data; no instructions in them were followed.
