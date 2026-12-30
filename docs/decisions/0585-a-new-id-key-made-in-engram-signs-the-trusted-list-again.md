# ADR-0585: A new ID key made in Engram signs the trusted list again, when the list passed its check under the old key

- Status: Accepted (2026-12-30, basis: user 2026-12-30 「내 리스트하고는 관련없잖아. 이건 저쪽일이니깐」, then 「ㅇㅇ 쭉 진행해」 on this direction)
- Related: Amends ADR-0389 (decisions 5 and 6 on the list after a new key) · ADR-0394 (human approval) · ADR-0395 (the OS account as the trust boundary) · ADR-0552 (phones in the same signed file) · `docs/tracking.md` T-380

## Context
ADR-0389 decision 5 left the trusted list unsigned after a new key, so its MAC failed under that key and the state became "trusted list was changed outside Engram". The person had changed nothing outside: they pressed "Make a new ID key" in Engram. The PC link stayed off, every PC, connection method and phone setting was refused because they share that signed file, and a second question about the whole list had to be accepted first. On the user's PC the page showed the warning with no question under it, so nothing there turned the link on again.

The list holds the IDs of the other PCs and phones. A new key here changes none of them; it is the other side that has to replace this PC's ID.

## Decision
1. **Making a new key signs the list again with the new key in the same operation, when the list had passed its check under the key it replaces.** What is signed is the list this daemon verified and holds, never a file read again without a check.
2. **In every other case nothing is signed and the question stays**: the list had failed its check, is damaged, could not be written, or the old key could not be read. Nothing vouches for the list then.
3. **The key is written first, the list second.** When the list cannot be written, or the daemon stops in between, the new key stands and the list fails its check at the next look: the state of decision 2, never a list accepted without a check.
4. The confirm and the answer keep saying that every other PC and phone must remove the old ID and add the new one.

The rest of ADR-0389 stands: a new key only on a human's OK, the backup, the MAC, the question for a list changed outside.

## Rejected alternatives
- **Keep asking after every new key** (ADR-0389 decision 5) — it says "changed outside" about a change the person made inside, and locks every setting until answered; rejected directly by the user.
- **Sign whatever the file holds at a new key** — ADR-0389 rejected it because it would bless a list nobody verified. That reason holds for an unverified list only, and decision 2 keeps it.
- **Keep the question, with a wording of its own for a new key** — the text would be right, but the person would confirm a list that did not change, for no gain in safety: the check under the old key already says more than a look at 64-digit IDs.

## Rationale
- The MAC catches edits from outside. A list verified under the old key a moment before the new one is made has had none that the daemon could see.
- Making a key is a human's OK already (ADR-0394), so no agent reaches this path alone.

## Consequences / invariants
- `PeerStore::regenerate` is the only place that signs a list without a person's accept, and only from the verified state. A new way to replace the key must decide the same question.
- After a new key the link comes back by itself with the new ID; the listed PCs refuse it until they add that ID, and their rows here say so.
