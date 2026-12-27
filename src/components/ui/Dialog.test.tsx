// The shared dialog (ui-rules R25, R28): its name, its body as the description of a question, its button row, and that the policy it is given
// reaches `Modal`.

import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useRef } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Button, TextLink } from './Button'
import { Dialog } from './Dialog'

afterEach(cleanup)

const description = (el: HTMLElement) => document.getElementById(el.getAttribute('aria-describedby') ?? '')?.textContent

describe('Dialog', () => {
  it('is named by its title; a question is described by its body, a form is not', () => {
    render(
      <Dialog onBack="must-answer" testId="ask" role="alertdialog" title="Remove it?" actions={<Button>Remove</Button>}>
        <p>No files will be deleted.</p>
      </Dialog>,
    )
    expect(description(screen.getByRole('alertdialog', { name: 'Remove it?' }))).toBe('No files will be deleted.')
    cleanup()
    render(
      <Dialog onBack="must-answer" testId="form" title="Add PC" actions={<Button>Add</Button>}>
        <p>Copy the ID.</p>
      </Dialog>,
    )
    expect(screen.getByRole('dialog', { name: 'Add PC' }).hasAttribute('aria-describedby')).toBe(false)
  })

  it('without a body there is no empty box between the title and the buttons, and nothing to describe it', () => {
    render(
      <Dialog onBack="must-answer" testId="ask" role="alertdialog" title="Save changes?" actions={<Button>Save</Button>}>
        {false}
      </Dialog>,
    )
    const dialog = screen.getByRole('alertdialog')
    expect(dialog.hasAttribute('aria-describedby')).toBe(false)
    expect([...dialog.children].map(el => el.textContent)).toEqual(['Save changes?', 'Save'])
  })

  it('draws the buttons in the order given, after the body', () => {
    render(
      <Dialog onBack="must-answer"
        testId="ask"
        title="Save changes?"
        actions={
          <>
            <TextLink>Don't save</TextLink>
            <Button>Cancel</Button>
            <Button kind="main">Save</Button>
          </>
        }
      >
        <input aria-label="Name" />
      </Dialog>,
    )
    expect([...screen.getByRole('dialog').querySelectorAll('input, button')].map(el => el.textContent)).toEqual(['', "Don't save", 'Cancel', 'Save'])
  })

  it('takes the width it is given, and passes Esc, the first focus and the hold on to the modal', () => {
    const escape = vi.fn()
    function Ask({ appearedByItself }: { appearedByItself?: boolean }) {
      const main = useRef<HTMLButtonElement>(null)
      return (
        <Dialog onBack="must-answer"
          testId="ask"
          title="Go on?"
          maxWidth={440}
          appearedByItself={appearedByItself}
          initialFocus={main}
          onEscape={escape}
          actions={<Button ref={main}>Go on</Button>}
        />
      )
    }
    const { rerender } = render(<Ask key="1" />)
    expect([screen.getByRole('dialog').style.maxWidth, screen.getByRole('dialog').style.width]).toEqual(['440px', '100%'])
    expect(document.activeElement).toBe(screen.getByRole('button'))
    fireEvent.keyDown(screen.getByRole('button'), { key: 'Escape' })
    expect(escape).toHaveBeenCalledTimes(1)
    rerender(<Ask key="2" appearedByItself />)
    expect(document.activeElement).toBe(screen.getByRole('dialog'))
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' })
    expect(escape).toHaveBeenCalledTimes(1)
  })
})
