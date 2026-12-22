// The body of the mount-rename confirmation: what the daemon's plan says the rename will rewrite, leave as it is and re-point
//   (PRD R9 — the plan modal). The confirmation itself is the shared `ConfirmDialog`.

import { t } from '../../../i18n'
import { mountStateCue } from '../mountState'
import type { RenameAsk } from './mountActions'

const LIST = { margin: '2px 0 8px', paddingLeft: 16, maxHeight: 160, overflowY: 'auto' } as const

export function RenamePlanBody({ ask }: { ask: RenameAsk }) {
  const { plan } = ask
  const files = plan.files.filter(f => f.paths.length > 0)
  const pointing = plan.alreadyPointing
  return (
    <div data-testid="library-mount-rename-plan">
      {ask.changed && <p style={{ margin: '0 0 8px', color: 'var(--cue-warning)' }}>{t('libraryMount.planChanged')}</p>}
      {files.length > 0 && (
        <>
          <p style={{ margin: 0 }}>{t('libraryMount.planFiles')}</p>
          {files.map(f => (
            <div key={f.mount}>
              <div style={{ fontWeight: 600 }}>
                {f.mount} {f.git === true && <span style={{ fontWeight: 'normal' }}>{t('libraryMount.planGit')}</span>}
              </div>
              <ul style={LIST}>
                {f.paths.map(p => (
                  <li key={p}>{p}</li>
                ))}
              </ul>
            </div>
          ))}
        </>
      )}
      {plan.unread.length > 0 && (
        <>
          <p style={{ margin: 0 }}>{t('libraryMount.planUnread')}</p>
          {plan.unread.map(u => (
            <div key={u.mount}>
              <div style={{ fontWeight: 600 }} title={u.why ?? undefined}>
                <span style={{ color: 'var(--cue-warning)' }}>⚠</span> {u.mount} {mountStateCue(u.state, u.why)?.label}
              </div>
              {u.paths === null ? (
                <p style={{ margin: '2px 0 8px', paddingLeft: 16 }}>{t('libraryMount.planUnreadUnknown')}</p>
              ) : (
                <ul style={LIST}>
                  {u.paths.map(p => (
                    <li key={p}>{p}</li>
                  ))}
                </ul>
              )}
            </div>
          ))}
        </>
      )}
      {plan.agents.length > 0 && <p style={{ margin: '0 0 8px' }}>{t('libraryMount.planAgents', { names: plan.agents.join(', ') })}</p>}
      {(pointing.presets > 0 || pointing.agents > 0) && (
        <p style={{ margin: 0 }}>
          {t('libraryMount.planAlready', { presets: String(pointing.presets), agents: String(pointing.agents), to: ask.to })}
        </p>
      )}
    </div>
  )
}
