// "New ▸" and the name edit right after it (PRD R17): the item is made under its English default name — numbered past the names the
//   folder already shows, and again past a `name-exists` refusal (a filtered list does not show every name) — and a later Enter in
//   the name field renames it. The LLM makes the same with `library.newFolder` / `library.newFile` and renames with `library.rename`.

import { BusCommandError } from '../../../api/agentClient'
import type { LibraryRenameOk } from '../../../api/busTypes'
import { agentClient } from '../../../api/clientFactory'
import { followReply, moveReplyMap } from '../../../components/preset/draftReplies'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { failureWhy } from '../detail/detailWords'
import { firstFreeNumber, numberedName, parentFolder, type NewItemKind } from './listRows'

/** How many numbered names past the first free one a create tries when the daemon keeps answering `name-exists`. */
const NAME_ATTEMPTS = 20

/**
 * Makes `kind` in `folder` and resolves its library path. `taken` = the names the folder shows now; `generation` = the mounts'
 * `root_generation` the screen read (`library.status`) — a mount changed since refuses (`root-generation-stale`) instead of writing
 * into another folder.
 */
export async function createNewItem(
  folder: string,
  kind: NewItemKind,
  taken: Iterable<string>,
  generation: bigint,
): Promise<string> {
  const isFolder = kind.file === null
  // hooks.json is the marker name itself — it never takes a number.
  const first = kind.file === 'Hook' ? 1 : firstFreeNumber(kind.defaultName, isFolder, taken)
  const last = kind.file === 'Hook' ? 1 : first + NAME_ATTEMPTS - 1
  for (let n = first; ; n += 1) {
    const name = numberedName(kind.defaultName, n, isFolder)
    try {
      const made =
        kind.file === null
          ? await agentClient.busCommand('library.newFolder', { parent: folder, name, root_generation: generation })
          : await agentClient.busCommand('library.newFile', { folder, name, kind: kind.file, root_generation: generation })
      return made.path
    } catch (e) {
      if (!(e instanceof BusCommandError && isNameExists(e)) || n >= last) throw e
    }
  }
}

// A library refusal carries its word in `args.code` (`{code, args}` — the `library.*` summaries in `commands.schema.json`).
function isNameExists(e: BusCommandError): boolean {
  return e.args?.code === 'name-exists'
}

type RenameRow = LibraryRenameOk['items'][number]

/**
 * A rename the daemon answered with a row that was not done. `why` = the reason for the person; `message` = the daemon's code and
 * arguments, for the log.
 */
export class RenameRefused extends Error {
  readonly why: string

  constructor(row: RenameRow, name: string) {
    super(`${row.status} ${JSON.stringify({ code: row.code, args: row.args })}`)
    this.name = 'RenameRefused'
    this.why = refusedWhy(row, name)
  }
}

/** Why `row` was not renamed to `name` — never the daemon's code: a reason without words of its own gives the system's (`why`). */
function refusedWhy(row: RenameRow, name: string): string {
  switch (row.code) {
    case 'name-exists':
      return t('libraryList.nameTaken', { name })
    case 'not-found':
    case 'path-through-link':
    case 'library-unavailable':
      return failureWhy({ code: row.code })
    default: {
      const why = (row.args as Record<string, unknown> | null)?.why
      return typeof why === 'string' && why !== '' ? escapeControls(why) : t('libraryList.whyUnexpected')
    }
  }
}

/**
 * Renames the item at `path` to `name` and resolves its new path; `generation` as `createNewItem`'s — the one it was made under. The
 * drafts of daemon `daemonId` (`null` = not known yet) follow the reply before it resolves (ADR-0525 decision 3); `drafts` = why they
 * did not, `null` = they did. A taken name or a failed rename is no error of the command but the `status` of its answer's row: it
 * rejects with `RenameRefused`, the drafts untouched. `skipped` is no refusal: the item has that name already (`in-place`).
 */
// ADR-0581
export async function renameItem(
  path: string,
  name: string,
  generation: bigint,
  daemonId: string | null,
): Promise<{ path: string; drafts: string | null }> {
  const answer = await agentClient.busCommand('library.rename', { path, name, root_generation: generation })
  const refused = answer.items.find(row => row.status === 'conflict' || row.status === 'failed')
  if (refused !== undefined) throw new RenameRefused(refused, name)
  const drafts = await followReply(daemonId, () => moveReplyMap(answer))
  const parent = parentFolder(path)
  return { path: parent === null ? name : `${parent}/${name}`, drafts }
}
