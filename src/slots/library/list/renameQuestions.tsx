// The questions a rename in the library list asks before it goes on, for the shared confirmation (`ConfirmDialog`): Cancel is the default
//   in each, and none has "Do not ask me again".
// ADR-0581

import type { ConfirmOptions } from '../../../components/ui/ConfirmDialog'
import { t } from '../../../i18n'
import { parentFolder } from './listRows'
import type { ReferencesAsk } from './newItem'
import { ReferrerList, referrerCount, roleLine } from './ReferrerList'

function rename(from: string, to: string) {
  return { title: t('libraryMount.planTitle', { from, to }), confirmLabel: t('libraryList.rename') }
}

/** A file's extension changed or dropped: it can leave the list while its references follow it. */
export function extensionQuestion(from: string, to: string): ConfirmOptions {
  return { ...rename(from, to), testId: 'library-rename-extension', body: t('libraryList.extensionBody') }
}

/** What the daemon asks about the references to `path`; 'alternative' = rename and remove them too, offered where it can be done. */
export function referencesQuestion(path: string, to: string, ask: ReferencesAsk): ConfirmOptions {
  const cut = path.lastIndexOf('/')
  const folder = parentFolder(path) ?? path
  const name = folder.slice(folder.lastIndexOf('/') + 1)
  const count = referrerCount(ask.plan)
  const question = {
    ...rename(path.slice(cut + 1), to),
    testId: 'library-rename-references',
    body: (
      <div className="flex flex-col gap-3">
        {ask.changed && (
          <p className="m-0" style={{ color: 'var(--cue-warning)' }}>
            {t('libraryMount.planChanged')}
          </p>
        )}
        {ask.marker !== null && <p className="m-0">{t(ask.marker === 'skill' ? 'libraryList.withoutSkill' : 'libraryList.withoutHook', { name })}</p>}
        {count > 0 && <p className="m-0">{count === 1 ? t('libraryList.referencedByOne') : t('libraryList.referencedBy', { n: String(count) })}</p>}
        <ReferrerList plan={ask.plan} />
        {ask.plan.roles.map(role => (
          <p key={role} className="m-0">
            {roleLine(role)}
          </p>
        ))}
      </div>
    ),
  }
  // Its three buttons need 380 px in one row, the ordinary width leaves 354.
  return ask.digest === null ? question : { ...question, maxWidth: 440, alternativeLabel: t('libraryList.renameDetach') }
}
