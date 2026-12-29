# TRD - a streaming chat leaves the page room between two drawings (S90 item 13)

- Status: Implemented · 2026-12-30 · keeps ADR-0044, 0145, 0226, 0231, 0239, 0241, 0242, 0244 as they are
- Sources: P = `docs/refactoring/page-survey-2026-12-28/performance.md` finding 1; M = `docs/process/S76-chat-rerender/README.md` (measured: main thread per streamed delta 39 / 61 ms at 100 turns, 78 / 116 ms at 300, median / p95; headless Edge, production build, a machine 54 to 96 % busy, not WebView2); A = `.claude/handoff/attachments/20261227-code-cleanup/chat-rig/after.md` "Streaming" (100 deltas 30 ms apart at 300 turns: 37 to 41 drawings, main thread about 100 % busy).

## 1. What is wrong today
`RichSlot.tsx` asks for a drawing after every message of output, and one drawing goes over the whole conversation. React merges what waits while it draws, so messages do not pile up, but the drawings run back to back: in a long conversation the main thread is busy all the time an answer streams (A), and a key typed in any slot of that window waits for the drawing that runs and often the next. S76 left "at most one update per animation frame, only if it is still heavy". That would change little: a drawing (39 or 78 ms) is longer than a frame (16.7 ms).

## 2. Decisions
1. **After a drawing the chat stays quiet for 50 ms, then draws all that came meanwhile in one step**: rows, queued list, turn done, unended history, the release of `awaiting`. In between only the accumulator is fed. The 50 ms count from React's commit of the last publish, not from the publish, so the page has them free however long a drawing takes: about 44 % busy at 100 turns and 61 % at 300 by M's medians, instead of 100 %.
   50 ms: the documented example of the throttle in the AI SDK's `useChat` (https://ai-sdk.dev/docs/ai-sdk-ui/chatbot); up to 20 drawings a second still read as streaming. To be confirmed by measuring 0 (today), 50 and 100 ms; if 100 is clearly better for a key at 300 turns and not visibly jerkier, main decides.
2. **The first change after a quiet time is published at once**, in the callback as today. Every publish opens the wait; quiet = a wait that ended with nothing waiting.
   One exception (found in the code review): while no turn runs and an input is queued, a message waits for the quiet time first, unless an interrupt is pending. On an ordinary send `Queued` and `Delivered` come a few ms apart, and `Queued` drawn alone turned the wait row off and put the text into the queued list for a moment.
3. **What is measured on the message stays on the message**: the seq filter, the tag gate, `acc.feed`, the turn boundary that lifts "interrupting" (ADR-0244), and whether a message may release `awaiting` (ADR-0241), kept as "one of the messages since the last publish may".
4. **What must not be drawn apart is published at once, in the same step** (it flushes what waits):
   - a turn boundary after the first `'live'`, with the lift of "interrupting": else the wait row and `data-rich-interruptible` come back for a moment;
   - the message that starts a turn: else the wait row goes off until the end of the quiet time;
   - every phase, before it is set, so "restore complete" is never drawn with rows missing (ADR-0145, 0226);
   - the two other writes of the queued list (the answer of `listQueuedInputs`, the tag0 branch): else a delivered text is for a moment neither in the list nor in the conversation, and an empty chat shows its first screen. Every write of the queued list goes through the one publish;
   - a send that sets `awaiting`, before it does: a release from before the send must not end the new wait.
5. **A clearing (`onReset`), a new subscription and an unmount drop what waits**: it belongs to what is being cleared.
6. **A timer, no animation frames**: they stand still in a minimised window (`DomSlot.tsx` says so and uses a timer), and WebView2 calls hidden windows visible (`components/ui/windowShown.ts`). Where the browser slows timers down in a hidden page (Chromium: once a second), a message that comes when the 50 ms are over publishes by itself.
7. A replay is one drawing: its messages and `'live'` come in one task (`protocolClient`).
8. Not here: chats in hidden tabs draw as today (P (c)); the cost of one drawing (P (d), (e)).

## 3. Boundaries
One small helper beside `RichSlot.tsx`, pure of React (`changed()`, `flush()`, `drop()`, `drawn()` = the commit), held in a ref, dropped by the subscription effect's cleanup; the send path uses it too. The accumulator, the view and the protocol client are not touched.

## 4. Tests
- Helper: first change at once; many changes in one wait give one more publish; the wait starts at `drawn()`; a publish that causes no commit does not block for ever; a late timer; drop; flush with nothing waiting does nothing.
- RichSlot: a burst ends in the right state; `'live'` after a burst; a clearing after a burst; interrupt, delta and end inside one wait, with no step in which the wait row is back; the queued answer while `Delivered` waits; a release followed by a message that may not release; a send while something waits; unmount; StrictMode.
- `RichSlot.test.tsx` feeds one message per step and reads at once: it gets one `drawn()` helper on virtual time, and no assertion is loosened.
- Before and after, headless Edge, production bundle, 0 / 50 / 100 ms: 200 messages 20 ms apart at 100 and 300 turns: busy share of the main thread, drawings a second, key to paint while it streams, time from the last message to the last drawing.

## 5. Risks
- An answer's text is up to 50 ms and a drawing later on the screen while it streams.
- Scroll follow (ADR-0242) sees fewer, larger steps.
- Known limit: a late message drawn just after a send, then Esc, then `Queued` and the hand-over, all within 50 ms, leave "interrupting" on until the turn ends. Cure if it is ever seen: flush instead of `defer()` while an interrupt is pending and no turn runs (tried in the review, all tests pass).
- When the hand-over comes later than 50 ms after `Queued`, a sent text is in neither the box nor the list for 55 to 71 ms (4 to 22 ms before); the wait row stands meanwhile.

## Review record
Passed 2026-12-30 with this draft · one reviewer, one family (user setting) · one round: three musts (one drawing per frame bounds nothing; the end of an interrupted turn; two writes of the queued list) and five recommendations, all worked in. The wait counted from the commit is the reviewer's idea.
