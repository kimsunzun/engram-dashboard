// ADR-0475: the runtime panels of an agent slot — while the agent waits for its runtime adapter (`Preparing`) the slot shows that adapter's progress, and after a
//   preparing launch failed (the profile's last failure `RuntimeFailed`) it shows the reason with a start action, whether or not the slot mounted before.
// Both cover the slot like the absence veil (`SlotUnavailableVeil` — same layer, the content under it is kept) and are drawn where the veil would be, chosen by one
//   `SlotAbsenceCover` that the terminal, DOM and chat renderers share.
// ADR-0452: a decision-7 surface — it reads the data the LLM reads (progress = bus `runtime.status`, the failure = `agent.list`'s `failed` field) and carries no download logic.

import { useEffect, useState } from 'react'
import { Ban, LoaderCircle } from 'lucide-react'

import { agentClient } from '../../api/clientFactory'
import type { ViewPhase } from '../../api/agentClient'
import type { RuntimeRef, RuntimeSnapshot } from '../../api/types'
import type { RuntimeEntry } from '../../../crates/engram-dashboard-protocol/bindings/RuntimeEntry'
import type { RuntimeState } from '../../../crates/engram-dashboard-protocol/bindings/RuntimeState'
import { useAgentStore } from '../../store/agentStore'
import { refreshProfiles } from '../../store/eventBus'
import { useRuntimeStore } from '../../store/runtimeStore'
import { failureSpec } from '../agent/failureKinds'
import { SlotUnavailableVeil } from './SlotUnavailableVeil'
import { t, type StringKey } from '../../i18n'
import '../ui/loading-panel.css' // The spinner's rotation (`engram-loading-spinner` — always spins, the rule in that file).

/** `RuntimeState` doc (protocol bindings): a receiver showing a non-terminal entry asks `runtime.status` again every 5 s. */
const RUNTIME_POLL_MS = 5_000

/** The terminal words of `RuntimeState` — the entry stops moving, so asking again would show nothing new. */
const TERMINAL_STATES: ReadonlySet<RuntimeState> = new Set(['Ready', 'Override', 'Failed', 'Unavailable'])

const STATE_WORDS: Record<RuntimeState, Extract<StringKey, `runtime.state${string}`>> = {
  Unavailable: 'runtime.stateUnavailable',
  Queued: 'runtime.stateQueued',
  Downloading: 'runtime.stateDownloading',
  Verifying: 'runtime.stateVerifying',
  Unpacking: 'runtime.stateUnpacking',
  Installing: 'runtime.stateInstalling',
  Ready: 'runtime.stateReady',
  Override: 'runtime.stateOverride',
  Failed: 'runtime.stateFailed',
}

function adapterEntry(snapshot: RuntimeSnapshot | null, runtime: RuntimeRef): RuntimeEntry | null {
  return snapshot?.adapters.find(a => a.plugin === runtime.plugin && a.adapter === runtime.adapter)?.entry ?? null
}

function megabytes(bytes: number): string {
  return (bytes / 1_000_000).toFixed(1)
}

/** Bytes so far (and the announced total) while downloading; null otherwise. */
function progressText(entry: RuntimeEntry | null): string | null {
  if (entry?.state !== 'Downloading' || entry.bytes === null) return null
  return entry.total === null
    ? t('runtime.progressNoTotal', { done: megabytes(entry.bytes) })
    : t('runtime.progress', { done: megabytes(entry.bytes), total: megabytes(entry.total) })
}

/**
 * The adapter's entry in this window's runtime reading — watches the store while mounted (one ask now, again on each reconnect) and asks every
 *   `RUNTIME_POLL_MS` while the entry is not terminal, not read yet, or no answer of this mount or reconnect has come back (a cached terminal state
 *   may be an older connection's; a failed ask is retried on the next tick).
 */
function useRuntimeEntry(runtime: RuntimeRef): RuntimeEntry | null {
  useEffect(() => useRuntimeStore.getState().watch(), [])
  const entry = useRuntimeStore(s => adapterEntry(s.snapshot, runtime))
  const answered = useRuntimeStore(s => s.answered)
  const settled = answered && entry !== null && TERMINAL_STATES.has(entry.state)
  useEffect(() => {
    if (settled) return
    const timer = setInterval(() => void useRuntimeStore.getState().refresh(), RUNTIME_POLL_MS)
    return () => clearInterval(timer)
  }, [settled])
  return entry
}

/** The progress of the runtime adapter a preparing agent waits for. Takes no pointer — the conversation under it still scrolls (same as the veil). */
export function RuntimePreparingPanel({ runtime }: { runtime: RuntimeRef }) {
  const entry = useRuntimeEntry(runtime)
  const progress = progressText(entry)
  const fraction =
    entry?.state === 'Downloading' && entry.bytes !== null && entry.total !== null && entry.total > 0
      ? Math.min(1, entry.bytes / entry.total)
      : null
  const reason = entry?.state === 'Failed' || entry?.state === 'Unavailable' ? entry.reason : null
  return (
    <div
      role="status"
      data-runtime-preparing={`${runtime.plugin}/${runtime.adapter}`}
      data-runtime-state={entry?.state ?? 'unknown'}
      className="pointer-events-none absolute inset-0 z-20 flex flex-col items-center justify-center gap-2 bg-background/70 px-4 text-center text-muted"
    >
      <LoaderCircle aria-hidden className="engram-loading-spinner size-8" />
      <div className="text-[13px] text-foreground">{t('runtime.preparing')}</div>
      <div className="max-w-full truncate text-[12px]">
        {runtime.plugin} / {runtime.adapter}
      </div>
      <div className="text-[12px]" data-runtime-progress={progress ?? undefined}>
        {entry === null ? t('runtime.stateUnknown') : t(STATE_WORDS[entry.state])}
        {progress !== null && ` · ${progress}`}
      </div>
      {fraction !== null && (
        <div className="h-1 w-48 max-w-full overflow-hidden rounded bg-[var(--usage-track)]">
          <div className="h-full bg-accent" style={{ width: `${Math.round(fraction * 100)}%` }} />
        </div>
      )}
      {reason !== null && <div className="max-w-[560px] whitespace-pre-wrap break-words text-[12px]">{reason}</div>}
    </div>
  )
}

/**
 * A preparing launch failed: the kind's line (`failureKinds`), the record's reason text and a start action — the same activation as double-clicking the
 *   reserved node (`AgentList`); the LLM's is the bus `agent.spawn`.
 */
export function RuntimeFailurePanel({ agentId, reason }: { agentId: string; reason: string | null }) {
  const [starting, setStarting] = useState(false)
  const [startError, setStartError] = useState<string | null>(null)
  const spec = failureSpec('RuntimeFailed')
  const start = (): void => {
    if (starting) return
    setStarting(true)
    setStartError(null)
    agentClient
      .spawnProfile(agentId, false)
      .then(() => refreshProfiles())
      .catch((err: unknown) => {
        console.warn('[RuntimeFailurePanel] spawnProfile failed:', err)
        setStartError(String(err))
      })
      .finally(() => setStarting(false))
  }
  return (
    <div
      role="alert"
      data-runtime-failed={agentId}
      className="pointer-events-none absolute inset-0 z-20 flex flex-col items-center justify-center gap-2 bg-background/70 px-4 text-center text-muted"
    >
      <Ban aria-hidden className="size-8" style={{ color: 'var(--status-blocked)' }} />
      <div className="text-[13px] text-foreground">{spec.reason}</div>
      {reason !== null && (
        <div
          data-runtime-failure-reason=""
          className="pointer-events-auto max-h-[40%] max-w-[560px] overflow-auto whitespace-pre-wrap break-words text-[12px]"
        >
          {reason}
        </div>
      )}
      <button
        type="button"
        data-runtime-start=""
        disabled={starting}
        onClick={start}
        className="pointer-events-auto rounded border border-button-border bg-button px-3 py-1 text-[12px] text-foreground hover:border-accent disabled:opacity-50"
      >
        {t('runtime.start')}
      </button>
      {startError !== null && <div className="text-[12px]">{t('runtime.startFailed', { err: startError })}</div>}
    </div>
  )
}

/**
 * What an agent slot draws where its absence veil goes — the one chooser of the terminal, DOM and chat renderers, so a slot that kept any view shows the same panels.
 * - the agent is `Preparing` and the link is up → the progress panel (live data; a lost connection is the veil's to tell);
 * - the agent left the roster with the last failure `RuntimeFailed` → the failure panel with its reason and start action;
 * - anything else → the bare veil.
 * The leaf draws the failure panel itself for a slot that mounted no renderer (`LayoutLeaf`).
 */
// ADR-0475
export function SlotAbsenceCover({ agentId, connected, phase }: { agentId: string | null; connected: boolean; phase: ViewPhase | null }) {
  const agent = useAgentStore(s => s.agents.find(a => a.id === agentId) ?? null)
  const agentsLoaded = useAgentStore(s => s.agentsLoaded)
  // profiles is always an array in the real store; some slot test mocks omit it.
  const profile = useAgentStore(s => s.profiles?.find(p => p.id === agentId) ?? null)
  const status = agent?.status
  if (status?.type === 'Preparing' && connected) return <RuntimePreparingPanel runtime={status.runtime} />
  if (agentsLoaded && agent === null && profile?.last_failure === 'RuntimeFailed') {
    return <RuntimeFailurePanel agentId={profile.id} reason={profile.last_failure_reason} />
  }
  return <SlotUnavailableVeil phase={phase} />
}
