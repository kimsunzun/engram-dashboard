// The body of the mount-rename confirmation: what the daemon's plan says the rename will rewrite, leave as it is and re-point
//   (PRD R9 — the plan modal). The confirmation itself is the shared `ConfirmDialog`.

import { t } from '../../../i18n'
import { mountStateCue } from '../mountState'
import type { RenameAsk } from './mountActions'

/** What the rename touches, by mount: the facts, apart from the sentence over them. */
const BLOCK = 'ui-dialog-block mt-1.5 flex max-h-[160px] flex-col gap-2 overflow-y-auto'
const LIST = 'm-0 list-none p-0'

export function RenamePlanBody({ ask }: { ask: RenameAsk }) {
  const { plan } = ask
  const files = plan.files.filter(f => f.paths.length > 0)
  const pointing = plan.alreadyPointing
  return (
    <div data-testid="library-mount-rename-plan" className="flex flex-col gap-3">
      {ask.changed && <p className="m-0" style={{ color: 'var(--cue-warning)' }}>{t('libraryMount.planChanged')}</p>}
      {files.length > 0 && (
        <div>
          <p className="m-0">{t('libraryMount.planFiles')}</p>
          <div className={BLOCK}>
            {files.map(f => (
              <div key={f.mount}>
                <div style={{ fontWeight: 600 }}>
                  {f.mount} {f.git === true && <span style={{ fontWeight: 'normal' }}>{t('libraryMount.planGit')}</span>}
                </div>
                <ul className={LIST}>
                  {f.paths.map(p => (
                    <li key={p}>{p}</li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        </div>
      )}
      {plan.unread.length > 0 && (
        <div>
          <p className="m-0">{t('libraryMount.planUnread')}</p>
          <div className={BLOCK}>
            {plan.unread.map(u => (
              <div key={u.mount}>
                <div style={{ fontWeight: 600 }} title={u.why ?? undefined}>
                  <span style={{ color: 'var(--cue-warning)' }}>⚠</span> {u.mount} {mountStateCue(u.state, u.why)?.label}
                </div>
                {u.paths === null ? (
                  <p className="m-0">{t('libraryMount.planUnreadUnknown')}</p>
                ) : (
                  <ul className={LIST}>
                    {u.paths.map(p => (
                      <li key={p}>{p}</li>
                    ))}
                  </ul>
                )}
              </div>
            ))}
          </div>
        </div>
      )}
      {plan.agents.length > 0 && <p className="m-0">{t('libraryMount.planAgents', { names: plan.agents.join(', ') })}</p>}
      {(pointing.presets > 0 || pointing.agents > 0) && (
        <p className="m-0">
          {t('libraryMount.planAlready', { presets: String(pointing.presets), agents: String(pointing.agents), to: ask.to })}
        </p>
      )}
    </div>
  )
}
