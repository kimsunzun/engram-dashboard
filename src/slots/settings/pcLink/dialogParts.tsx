// What the PC dialogs show and do not let anyone change — the ID, how the link runs — under a label like a field's.

import type { ReactNode } from 'react'

export function ReadOnlyValue({ label, testId, children }: { label: string; testId: string; children: ReactNode }) {
  return (
    <div className="ui-field" data-labelled="">
      <div className="ui-field-label">{label}</div>
      <div className="ui-dialog-block" data-testid={testId}>
        {children}
      </div>
    </div>
  )
}
