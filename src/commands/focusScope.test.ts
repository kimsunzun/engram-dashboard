import { afterEach, describe, expect, it } from 'vitest'

import { FOCUS_SCOPE_ATTR, focusedLibraryNumber, focusWithin, LIBRARY_SLOT_ATTR } from './focusScope'

afterEach(() => {
  document.body.innerHTML = ''
})

function scopeRoot(scope: string): HTMLElement {
  const root = document.createElement('div')
  root.setAttribute(FOCUS_SCOPE_ATTR, scope)
  document.body.appendChild(root)
  return root
}

function focusable(parent: HTMLElement): HTMLButtonElement {
  const button = document.createElement('button')
  parent.appendChild(button)
  button.focus()
  return button
}

describe('focusWithin', () => {
  it('a focused descendant of the marked root → true', () => {
    focusable(scopeRoot('ed'))
    expect(focusWithin('ed')).toBe(true)
  })

  it('the marked root itself focused → true', () => {
    const root = scopeRoot('ed')
    root.tabIndex = -1
    root.focus()
    expect(focusWithin('ed')).toBe(true)
  })

  it('a second marked element elsewhere (portal card) counts as the same scope', () => {
    scopeRoot('ed')
    focusable(scopeRoot('ed'))
    expect(focusWithin('ed')).toBe(true)
  })

  it('focus outside every marked element → false', () => {
    scopeRoot('ed')
    focusable(document.body)
    expect(focusWithin('ed')).toBe(false)
  })

  it('focus on <body> → false', () => {
    scopeRoot('ed')
    expect(document.activeElement).toBe(document.body)
    expect(focusWithin('ed')).toBe(false)
  })

  it('inside a scope of another name → false; a nested inner scope still sees its outer scope', () => {
    const outer = scopeRoot('outer')
    const inner = document.createElement('div')
    inner.setAttribute(FOCUS_SCOPE_ATTR, 'inner')
    outer.appendChild(inner)
    focusable(inner)
    expect(focusWithin('ed')).toBe(false)
    expect(focusWithin('inner')).toBe(true)
    expect(focusWithin('outer')).toBe(true)
  })
})

describe('focusedLibraryNumber', () => {
  function librarySlot(number: string): HTMLElement {
    const root = document.createElement('div')
    root.setAttribute(LIBRARY_SLOT_ATTR, number)
    document.body.appendChild(root)
    return root
  }

  it('the focus inside a library slot → its number', () => {
    librarySlot('1')
    focusable(librarySlot('3'))
    expect(focusedLibraryNumber()).toBe(3)
  })

  it('the focus outside every library slot, or on <body> → null', () => {
    librarySlot('2')
    expect(focusedLibraryNumber()).toBeNull()
    focusable(document.body)
    expect(focusedLibraryNumber()).toBeNull()
  })
})
