// A structural reply this window received, sent on to the shell's drafts (ADR-0525 decision 3 — amends ADR-0338 decision 8): every
//   draft of the daemon, open or not, follows a `library.move` · `rename` · `relink` · `delete` (and, when it comes, a `copy` that
//   overwrote) — the shell rewrites their lists and keys, and every view's undo history follows the map (`draftViews`). The reply
//   already went through, so a failure here does not undo the person's action: it is answered to the caller, which tells the person
//   who acted (failure-reporting rule a) — the drafts then keep the old paths, and a save of such a draft writes them back.
// A move, delete or rename by the LLM or another app does not reach the drafts (T-239 (3) — known limit).
// ADR-0525

import { agentClient } from '../../api/clientFactory'
import type { LibraryDeleteOk, LibraryMoveOk, LibraryRelinkOk } from '../../api/busTypes'
import { draftFailureText, type DraftMap } from '../../api/presetDrafts'
import { escapeControls } from '../../lib/launchText'
import { sendDraftMap } from './draftViews'
import { draftRefusalText } from './presetWords'

/** A move or rename reply as `draft_apply_map` rows: its pairs in order, the references it removed, the files it rewrote, what it trashed. */
export function moveReplyMap(reply: Pick<LibraryMoveOk, 'items' | 'mapping' | 'detached' | 'detached_exact' | 'written'>): DraftMap {
  return {
    mapping: reply.mapping.map(pair => ({ from: pair.from, to: pair.to, exact: pair.exact })),
    removed: reply.detached,
    removedExact: reply.detached_exact,
    written: reply.written,
    trashed: reply.items.filter(item => item.status === 'done').flatMap(item => item.trashed.map(row => `${row.mount}/${row.path}`)),
  }
}

/**
 * A delete reply as `draft_apply_map` rows: the drafts at and under what went are dropped; the references it removed leave the others' lists, so
 * the next save of one does not write them back.
 */
// ADR-0581
export function deleteReplyMap(reply: Pick<LibraryDeleteOk, 'items' | 'detached' | 'detached_exact' | 'written'>): DraftMap {
  return {
    mapping: [],
    removed: reply.detached,
    removedExact: reply.detached_exact,
    written: reply.written,
    trashed: reply.items.filter(item => item.status === 'done').map(item => item.path),
  }
}

/** A relink reply as `draft_apply_map` rows — its pairs are exact. */
export function relinkReplyMap(reply: Pick<LibraryRelinkOk, 'fixed' | 'written'>): DraftMap {
  return { mapping: reply.fixed.map(pair => ({ from: pair.from, to: pair.to, exact: true })), removed: [], removedExact: [], written: reply.written, trashed: [] }
}

/**
 * Sends the rows `rows` builds from a reply to the drafts of `daemonId` — `null` = not known here yet, read from `library.status`.
 * Nothing is sent for a reply that changed nothing. Resolves `null` once the drafts followed (or had nothing to follow), else why they
 * did not — for the caller's result line. Never rejects.
 */
export async function followReply(daemonId: string | null, rows: () => DraftMap): Promise<string | null> {
  try {
    const map = rows()
    if ([map.mapping, map.removed, map.removedExact, map.written, map.trashed].every(rows => rows.length === 0)) return null
    const id = daemonId ?? (await agentClient.busCommand('library.status', {})).daemon_id
    await sendDraftMap(id, map)
    return null
  } catch (e) {
    console.error(`[draftReplies] draft_apply_map failed: ${escapeControls(draftFailureText(e))}`)
    return draftRefusalText(e)
  }
}
