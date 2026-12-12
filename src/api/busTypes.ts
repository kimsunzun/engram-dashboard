// Bus command wire types = agent crate authority (the declarations beside their producers, `crates/engram-dashboard-agent`). ts-rs
// generates them into crates/engram-dashboard-agent/bindings/*.ts. The frontend does not redefine them (a source of drift) but
// re-exports them from this one place — bindings is outside the tsconfig include ("src"), so only this file changes when the path changes.
// The commands `agentClient.busCommand` sends are typed by these (`BusCommands` in agentClient.ts).
// ADR-0427: `library.referenceGraph` — arguments, answer and the rows the answer carries.
export type { LibraryReferenceGraphArgs } from '../../crates/engram-dashboard-agent/bindings/LibraryReferenceGraphArgs'
export type { LibraryReferenceGraphOk } from '../../crates/engram-dashboard-agent/bindings/LibraryReferenceGraphOk'
export type { GraphNodeRow } from '../../crates/engram-dashboard-agent/bindings/GraphNodeRow'
export type { GraphNodeKind } from '../../crates/engram-dashboard-agent/bindings/GraphNodeKind'
export type { GraphEdgeRow } from '../../crates/engram-dashboard-agent/bindings/GraphEdgeRow'
export type { UnavailableMountRow } from '../../crates/engram-dashboard-agent/bindings/UnavailableMountRow'
export type { ReasonRow } from '../../crates/engram-dashboard-agent/bindings/ReasonRow'
// ADR-0426: `library.refresh` — the reference graph's Refresh button.
export type { LibraryRefreshArgs } from '../../crates/engram-dashboard-agent/bindings/LibraryRefreshArgs'
export type { LibraryRefreshOk } from '../../crates/engram-dashboard-agent/bindings/LibraryRefreshOk'
// ADR-0441: `harness.list` — the agent harnesses and whether a create may pick each now.
export type { HarnessListArgs } from '../../crates/engram-dashboard-agent/bindings/HarnessListArgs'
export type { HarnessListOk } from '../../crates/engram-dashboard-agent/bindings/HarnessListOk'
export type { HarnessRow } from '../../crates/engram-dashboard-agent/bindings/HarnessRow'
// ADR-0469: `runtime.status` — the runtime store's progress.
export type { RuntimeStatusArgs } from '../../crates/engram-dashboard-agent/bindings/RuntimeStatusArgs'
export type { RuntimeStatusOk } from '../../crates/engram-dashboard-agent/bindings/RuntimeStatusOk'
export type { RuntimeEntryRow } from '../../crates/engram-dashboard-agent/bindings/RuntimeEntryRow'
