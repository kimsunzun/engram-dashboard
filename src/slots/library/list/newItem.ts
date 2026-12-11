// "New ▸" and the name edit right after it (PRD R17): the item is made under its English default name — numbered past the names the
//   folder already shows, and again past a `name-exists` refusal (a filtered list does not show every name) — and a later Enter in
//   the name field renames it. The LLM makes the same with `library.newFolder` / `library.newFile` and renames with `library.rename`.

import { BusCommandError } from '../../../api/agentClient'
import { agentClient } from '../../../api/clientFactory'
import { firstFreeNumber, numberedName, parentFolder, type NewItemKind } from './listRows'

/** How many numbered names past the first free one a create tries when the daemon keeps answering `name-exists`. */
const NAME_ATTEMPTS = 20

/**
 * Makes `kind` in `folder` and resolves its library path. `taken` = the names the folder shows now; `generation` = the mounts'
 * `root_generation` the screen read (`library.status`) — a mount changed since refuses (`root-generation-stale`) instead of writing
 * into another folder. `undefined` = the current mounts.
 */
export async function createNewItem(
  folder: string,
  kind: NewItemKind,
  taken: Iterable<string>,
  generation: bigint | undefined,
): Promise<string> {
  const pinned = generation === undefined ? {} : { root_generation: generation }
  const isFolder = kind.file === null
  // hooks.json is the marker name itself — it never takes a number.
  const first = kind.file === 'Hook' ? 1 : firstFreeNumber(kind.defaultName, isFolder, taken)
  const last = kind.file === 'Hook' ? 1 : first + NAME_ATTEMPTS - 1
  for (let n = first; ; n += 1) {
    const name = numberedName(kind.defaultName, n, isFolder)
    try {
      const made =
        kind.file === null
          ? await agentClient.busCommand('library.newFolder', { parent: folder, name, ...pinned })
          : await agentClient.busCommand('library.newFile', { folder, name, kind: kind.file, ...pinned })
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

/** Renames the item at `path` to `name` and resolves its new path; `generation` as `createNewItem`'s — the one it was made under. */
export async function renameItem(path: string, name: string, generation: bigint | undefined): Promise<string> {
  await agentClient.busCommand('library.rename', { path, name, ...(generation === undefined ? {} : { root_generation: generation }) })
  const parent = parentFolder(path)
  return parent === null ? name : `${parent}/${name}`
}
