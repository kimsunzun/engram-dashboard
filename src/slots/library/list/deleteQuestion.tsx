// The question before a delete in the library list, for the shared confirmation (`ConfirmDialog`): what goes, who refers to it and what is lost
//   (PRD R18). It comes for every delete, Cancel is the default, and it has no "Do not ask me again" while the screen shows no trash.
// ADR-0581

import type { ConfirmOptions } from '../../../components/ui/ConfirmDialog'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { lastPart, pathKey, samePath } from '../../../lib/libraryPath'
import { BUILT_IN_DEFAULT } from '../../../components/preset/agentTarget'
import type { DeleteAsk } from './deleteItems'
import { nameOnDisk, parentFolder, type ListItem } from './listRows'
import { ReferrerList, referrerCount, ReferrerRows, roleLine } from './ReferrerList'

/** How many names it lists before it counts the rest. */
const NAMES_SHOWN = 10

/** `names` in one line, the first ones and how many more. */
function inOneLine(names: readonly string[]): string {
  const more = names.length - NAMES_SHOWN
  return [...names.slice(0, NAMES_SHOWN), ...(more > 0 ? [t('pcLink.andMore', { count: String(more) })] : [])].join(', ')
}

/** How many of `names` are the same as a given one, compared as `samePath` does. */
function countNames(names: readonly string[]): (name: string) => number {
  const counts = new Map<string, number>()
  for (const name of names) counts.set(pathKey(name), (counts.get(pathKey(name)) ?? 0) + 1)
  return name => counts.get(pathKey(name)) ?? 0
}

/** Each path by its name, or whole where another one shares the name. */
function shortNames(paths: readonly string[]): string[] {
  const names = countNames(paths.map(lastPart))
  return paths.map(path => escapeControls(names(lastPart(path)) > 1 ? path : lastPart(path)))
}

interface RowName {
  name: string
  /** Which file or folder it is, where the row shows a name of its own (a skill's, from its SKILL.md): `name` is that one then. */
  onDisk: string | null
}

/**
 * Each of `items` by the name its row shows and the one it has on disk, once where they are the same. The path stands for the name on disk where
 * another one shares either name, or it lies in another folder than `folder`.
 */
function rowNames(items: readonly ListItem[], folder: string | null): RowName[] {
  const shown = countNames(items.map(item => item.name))
  const disk = countNames(items.map(nameOnDisk))
  return items.map(item => {
    const twice = shown(item.name) > 1 || disk(nameOnDisk(item)) > 1
    const onDisk = escapeControls(twice || parentFolder(item.path) !== folder ? item.path : nameOnDisk(item))
    return item.name === nameOnDisk(item) ? { name: onDisk, onDisk: null } : { name: escapeControls(item.name), onDisk }
  })
}

/** `items` in one line, named as the question about all of `asked` names them. */
export function namesLine(items: readonly ListItem[], folder: string | null, asked: readonly ListItem[] = items): string {
  const names = rowNames(asked, folder)
  return inOneLine(items.map(item => names[asked.indexOf(item)]).map(({ name, onDisk }) => (onDisk === null ? name : `${name} (${onDisk})`)))
}

/** The line of one item: `name`, the dimmer one after it, and for a folder that all in it goes too. */
function NameLine({ name: { name, onDisk }, folderish }: { name: RowName; folderish: boolean }) {
  const [before, after] = folderish ? t('libraryList.withContents', { name: '\n' }).split('\n') : ['', '']
  return (
    <>
      {before}
      {name}
      {onDisk !== null && <span className="text-muted"> {onDisk}</span>}
      {after}
    </>
  )
}

/** `folder` = the one the list showed at the press. */
export function deleteQuestion({ goes, plan, referenced, detachable, unsaved, changed }: DeleteAsk, folder: string | null): ConfirmOptions {
  const several = goes.length > 1
  const names = rowNames(goes.map(({ item }) => item), folder)
  // Whoever has a referrer is listed, however many there are.
  const listed = goes.map((_, i) => i).filter(i => i < NAMES_SHOWN || goes[i].plan !== null)
  const more = goes.length - listed.length
  const [only] = goes
  const title = escapeControls(only.item.name)
  const count = referrerCount(plan)
  const references = several
    ? count === 1
      ? t('libraryList.referenceThemOne')
      : t('libraryList.referenceThem', { n: String(count) })
    : count === 1
      ? t('libraryList.referencedByOne')
      : t('libraryList.referencedBy', { n: String(count) })
  /** The skill or hook that is none any more without this file. */
  const markers = goes.filter(({ item, plan: own }) => own !== null && (item.kind === 'SkillFile' || item.kind === 'HookFile'))
  const base = {
    testId: 'library-delete',
    title: several ? t('libraryList.deleteTitleMany', { n: String(goes.length) }) : t('libraryList.deleteTitle', { name: title }),
    danger: true,
    confirmLabel: t(referenced ? 'libraryList.deleteAnyway' : 'libraryList.delete'),
    body: (
      <div className="flex flex-col gap-3">
        {changed && (
          <p className="m-0" style={{ color: 'var(--cue-warning)' }}>
            {t('libraryMount.planChanged')}
          </p>
        )}
        {several && count > 0 && <p className="m-0">{references}</p>}
        {(several || only.item.folderish || names[0].onDisk !== null || names[0].name !== title) && (
          <div data-testid="library-delete-names" className="ui-dialog-block flex max-h-[260px] flex-col overflow-y-auto">
            {listed.map(i => {
              const own = goes[i].plan
              return (
                <div key={goes[i].item.path} className="wrap-anywhere">
                  <NameLine name={names[i]} folderish={goes[i].item.folderish} />
                  {several && own !== null && referrerCount(own) > 0 && (
                    <div data-testid="library-referrers" className="flex flex-col gap-2 pt-1 pb-2 pl-4 text-muted">
                      <ReferrerRows plan={own} />
                    </div>
                  )}
                </div>
              )
            })}
            {more > 0 && <div>{t('pcLink.andMore', { count: String(more) })}</div>}
          </div>
        )}
        {markers.map(({ item }) => (
          <p key={item.path} className="m-0">
            {t(item.kind === 'SkillFile' ? 'libraryList.withoutSkill' : 'libraryList.withoutHook', { name: escapeControls(lastPart(parentFolder(item.path) ?? item.path)) })}
          </p>
        ))}
        {!several && count > 0 && <p className="m-0">{references}</p>}
        {!several && <ReferrerList plan={plan} />}
        {plan.newAgentPresetResetsTo !== null && (
          <p className="m-0">
            {t('libraryList.newAgentPresetResets', {
              setting: t('settings.newAgentPreset'),
              preset: samePath(plan.newAgentPresetResetsTo, BUILT_IN_DEFAULT) ? t('presetEditorC.pickerDefault') : escapeControls(plan.newAgentPresetResetsTo),
            })}
          </p>
        )}
        {plan.roles.map(role => (
          <p key={role} className="m-0">
            {roleLine(role)}
          </p>
        ))}
        {(unsaved === null || unsaved.length > 0) && (
          <p className="m-0" style={{ color: 'var(--cue-warning)' }}>
            {unsaved === null ? t('libraryList.unsavedUnknown') : t('libraryList.unsavedLost', { names: inOneLine(shortNames(unsaved)) })}
          </p>
        )}
        <p className="m-0">{t(several ? 'libraryList.movedToTrashMany' : 'libraryList.movedToTrash')}</p>
        {goes.some(({ item }) => item.defaultState !== null) && (
          <p className="m-0">{t('libraryList.shippedBack', { command: t('libraryList.restoreDeletedDefaults') })}</p>
        )}
      </div>
    ),
  }
  // Its three buttons do not fit in one row of the ordinary width.
  return detachable ? { ...base, maxWidth: 500, alternativeLabel: t('libraryList.deleteDetach') } : base
}
