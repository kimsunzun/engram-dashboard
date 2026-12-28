# ADR-0554: A phone keeps asking after not-added and access-off refusals, each refusal has its own code and rule

- Status: Accepted (2026-12-27, basis: main session's judgment within the user's order of 2026-12-27, reviewed deep by two model families; decision 5 and the first consequence made more exact while building, 2026-12-28)
- Related: Amends ADR-0346 (decision 2 for a phone) · ADR-0342 (the page shows no daemon text) · ADR-0552 · `docs/process/S75-mobile-client/trd-phone-link.md` section 5.1

## Context

The shared driver stops for good at the first refusal: on one PC a refused token does not get better by asking again. A phone is refused as the normal first step, because the user pastes the PC's ID before pressing Add on the PC; and the transport reported every refusal but one as "could not connect".

## Decision

1. **Each refusal of the phone's door has its own close code:** not added · access off (told to registered phones only) · version, with the daemon's number.
2. **The runner gives the driver a rule per code.** Not added and never connected before: every 4 s for 10 minutes, then every 60 s, while the app is in front. Access off: every 60 s. Not added but connected before: stop, "removed", until the user asks again. Version: stop; one try when the app comes back to the front.
3. **Coming back to the front or a network change tries at once** in every state but "removed"; after more than 30 s away the old link is dropped without waiting for its timeout.
4. **The PC app keeps its rule:** a refusal stops at once.
5. **A person's press asks once in every state:** [Try again] also after a version refusal, unless this phone's app is the older one, and [Ask again] after "removed". It does not start the 10 minutes of decision 2 anew; [Ask again] and a new ID do. What the page asks by itself joins the attempt under way or gets the standing refusal.

## Rejected alternatives

- **A press on the phone after Add on the PC** - two screens, and the user stands at the PC. Grounds: weak; T3 Code, the closest product, retries by itself.
- **Retrying every refusal** - a removed phone would knock for ever and a version mismatch never heals by asking. Grounds: weak (judgment).
- **One code with a text** - the page must not read daemon text (ADR-0342). Grounds: code.

## Rationale

- T3 Code: "Waiting for approval on the host", every 4 s, 150 times, then more slowly (`docs/research/mobile-port-and-link-conventions-2026-12-27.md` question 10). 60 s = the peer link's own cap for a PC that is not paired yet. 30 s = the link's idle limit.

## Consequences / invariants

- Where the rule asks again (a phone), the shell's handshake waits for the close code and does not turn an early `Error` frame into a refusal of its own; on a PC that frame ends the attempt for good.
- A phone cannot tell "access off" from "not added" unless it is registered; its waiting text names both steps.
