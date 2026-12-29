// The question before a delete in the library list, for the shared confirmation (`ConfirmDialog`): what goes, who refers to it and what is lost
//   (PRD R18). It comes for every delete, Cancel is the default, and it has no "Do not ask me again" while the screen shows no trash.
// ADR-0581

import type { ConfirmOptions } from '../../../components/ui/ConfirmDialog'
import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { lastPart, samePath } from '../../../lib/libraryPath'
import { BUILT_IN_DEFAULT } from '../../../components/preset/agentTarget'
import type { DeleteAsk } from './deleteItems'
import { nameOnDisk, parentFolder, type ListItem } from './listRows'
import { ReferrerList, referrerCount, ReferrerRows, roleLine } from './ReferrerList'

/** How many names it lists before it counts the rest. */
const NAMES_SHOWN = 10

/** Each path by its name, or whole where another one shares the name or it lies in another folder than `folder` (absent = any will do). */
function shortNames(paths: readonly string[], folder?: string | null): string[] {
  const names = paths.map(lastPart)
  return paths.map((path, i) => {
    const twice = names.some((name, j) => j !== i && samePath(name, names[i]))
    return escapeControls(twice || (folder !== undefined && parentFolder(path) !== folder) ? path : names[i])
  })
}

/** `items` in one line, as the question names them. */
export function namesLine(items: readonly ListItem[], folder: string | null): string {
  const names = shortNames(items.map(item => item.path), folder)
  const more = names.length - NAMES_SHOWN
  return [...names.slice(0, NAMES_SHOWN), ...(more > 0 ? [t('pcLink.andMore', { count: String(more) })] : [])].join(', ')
}

/** `folder` = the one the list showed at the press. */
export function deleteQuestion({ goes, plan, referenced, detachable, unsaved, changed }: DeleteAsk, folder: string | null): ConfirmOptions {
  const several = goes.length > 1
  const names = shortNames(goes.map(({ item }) => item.path), folder)
  const line = (i: number) => (goes[i].item.folderish ? t('libraryList.withContents', { name: names[i] }) : names[i])
  // Whoever has a referrer is listed, however many there are.
  const listed = goes.map((_, i) => i).filter(i => i < NAMES_SHOWN || goes[i].plan !== null)
  const more = goes.length - listed.length
  const [only] = goes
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
    title: several ? t('libraryList.deleteTitleMany', { n: String(goes.length) }) : t('libraryList.deleteTitle', { name: escapeControls(nameOnDisk(only.item)) }),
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
        {(several || line(0) !== escapeControls(nameOnDisk(only.item))) && (
          <div data-testid="library-delete-names" className="ui-dialog-block flex max-h-[260px] flex-col overflow-y-auto">
            {listed.map(i => {
              const own = goes[i].plan
              return (
                <div key={goes[i].item.path} className="wrap-anywhere">
                  {line(i)}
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
            {unsaved === null ? t('libraryList.unsavedUnknown') : t('libraryList.unsavedLost', { names: shortNames(unsaved).join(', ') })}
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
