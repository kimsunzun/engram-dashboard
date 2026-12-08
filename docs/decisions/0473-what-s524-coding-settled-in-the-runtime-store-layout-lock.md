# ADR-0473: What S52.4 coding settled in the runtime store - layout, lock checks, GC gate and cancel

- Status: Accepted (2026-12-08, basis: S52.4 chunks 1–6, each through deep review (Claude lead + risk-axis + Codex) and QA; the commits f2fedb83, e5616063, 07bd6fd7, e6a5b690, 1b51f970, d232ac25 carry the details)
- Related: Amends ADR-0469 (Store layout) · ADR-0472 (built-ins ship in the installer) · ADR-0453 (trusted plugins) · `docs/tracking.md` T-166, T-167, T-168, T-170 (held review classes)

## Context
ADR-0469 recorded the store's design before coding and said chunk 7 would amend it with what coding settled. Six chunks changed or sharpened several points: the store layout, which lock entries are accepted, when GC may run, what diagnostics may show, and what `cancel()` guarantees.

## Decision
1. **Layout:** adapter installs live under `<data>/runtime/adapters/<plugin id>/<adapter key>/<12 hex>/`, not directly under the store root, because a plugin id may be `node` or another name the root uses (`runtime/layout.rs`). The plugin lock has no `node` field.
2. **Lock entries are allow-listed:** only the keys npm writes for a registry entry are accepted; `inBundle` is refused anywhere; every entry needs its own `resolved` and sha512 `integrity`; package names follow `validate-npm-package-name`'s `validForOldPackages` errors (so old names such as `events` and `buffer` pass); versions are strict SemVer; case collisions and over-long path components are refused (`runtime/lock.rs`). Third-party plugins whose locks use `inBundle` or `hasShrinkwrap` are therefore refused.
3. **GC gate:** a lock that reads fine but npm refuses (`LockProblem::NpmRefused`) keeps its folder under its byte hash and does not block GC; a missing built-in plugin blocks GC; module-load errors after the scan do not block GC (`HarnessRegistry::gc_blocker`). GC and the start sweep refuse to walk through links below the resolved store root; the store root itself may be a link.
4. **Diagnostics** name only the origin and a validated label (`<entry path>@<version>`), never URL paths, server text or npm output; npm failures surface as error codes only.
5. **Downloads** have a size cap per file on top of the time limits (`FetchLimits`), so a server that never ends its body is stopped.
6. **Cancel:** `cancel()` never waits for a listener; a listener call whose cancel check passed before `cancel()` may still start after it returns, none starts after `wait_exit` returns true, and `wait_exit` returns only after the worker and the notifier threads exit.
7. **Process trees:** `TreeRoot::end_after_exit` ends what is left after the root exits (Windows ends the Job; POSIX sends nothing after a reap).
8. **TLS:** rustls 0.23.48 deprecates the ring default provider's post-quantum key exchange path, so downloads use no post-quantum key exchange; accepted for now.

## Rejected alternatives
- Plugin folders directly under the store root (ADR-0469 decision 5) — a plugin id `node` collides with `node/`. (code)
- A deny-list of bad lock keys — each Codex round found another key outside the list; the allow-list closed the class. (review)
- Blocking GC on any lock problem — an npm-refused lock's folder is known and kept, so blocking would only stop cleanup for every other plugin. (weak)
- Echoing URLs or npm output in diagnostics, redacted — redaction findings repeated each round; showing only validated labels closed the class. (review)

## Rationale
Every point above came out of a review finding that repeated until the class was closed (S52.4 plan §8, chunk commit messages). Classes that repeated without closing are held, not decided: T-166 (names the OS cannot create), T-167 (diagnostics text, cancel inside dependency I/O), T-168 (POSIX npm tree end, reader lifetime), T-170 (link-check TOCTOU; a store panic leaves the store dead).

## Consequences / invariants
- A new lock key, phase or diagnostic must keep the allow-list and label-only rules (`runtime/lock.rs`, `runtime/npm.rs`).
- S52.5 must treat a store worker or notifier panic as a dead store (T-170) and restart snapshot revisions from 0 per daemon process.
