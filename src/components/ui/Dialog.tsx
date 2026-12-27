// ui-rules R25, R28: a dialog — title, body and button row in the shared frame. A screen gives the content; `Modal` owns the frame, the focus trap
//   and the only hold (ADR-0547). The look is in `uiParts.css`.
// `actions` = shared `Button`s in reading order: a quiet way out beside the question (`TextLink`, drawn at the left), the ordinary ones, the one
//   main button last.
// ADR-0546

import { useId, type ReactNode } from 'react'

import { hasContent } from './hasContent'
import { Modal, type ModalProps } from './Modal'
import './uiParts.css'

export interface DialogProps extends Omit<ModalProps, 'labelledBy' | 'fill' | 'padding' | 'children'> {
  title: ReactNode
  /** What goes under the title. */
  children?: ReactNode
  /** The button row (head). */
  actions: ReactNode
}

/** `maxWidth` = its width where the window has room (400 when absent). An `alertdialog` is described by its whole body unless `describedBy` names less. */
export function Dialog({ title, children, actions, role = 'dialog', maxWidth = 400, describedBy, ...modal }: DialogProps) {
  const titleId = useId()
  const bodyId = useId()
  const withBody = hasContent(children)
  return (
    <Modal
      {...modal}
      role={role}
      fill
      maxWidth={maxWidth}
      labelledBy={titleId}
      describedBy={describedBy ?? (withBody && role === 'alertdialog' ? bodyId : undefined)}
    >
      <h2 id={titleId} className="ui-dialog-title">
        {title}
      </h2>
      {withBody && (
        <div id={bodyId} className="ui-dialog-body">
          {children}
        </div>
      )}
      <div className="ui-dialog-actions">{actions}</div>
    </Modal>
  )
}
