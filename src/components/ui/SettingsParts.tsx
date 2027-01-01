// What every settings tab is built from (ui-rules R26, R32): the page, a card per group with its title above it, the row, and the list of tabs. A tab
//   gives its rows and controls and draws no card, title or spacing of its own.
// ★A row's description is always visible★ (settings-ui-conventions rule 8): one short line, a second only where ui-rules R32 allows one.

import { useContext, useId, type HTMLAttributes, type ReactNode } from 'react'

import { cn } from '../../lib/utils'
import { FieldError } from './Field'
import { GroupOffContext } from './groupOff'
import { hasContent } from './hasContent'
import './uiParts.css'

interface Marked {
  testId?: string
}

export function SettingsPage({ testId, className, ...rest }: HTMLAttributes<HTMLDivElement> & Marked) {
  return <div {...rest} data-testid={testId} className={cn('ui-settings-page', className)} />
}

export interface SettingsGroupProps extends Omit<HTMLAttributes<HTMLElement>, 'title'>, Marked {
  /** Above the card. A group without one (a page's master switch) names itself with `aria-label` / `aria-labelledby`. */
  title?: ReactNode
  /** At the right end of the title line ([Add PC]). */
  action?: ReactNode
  /** A line under the card about the whole group. */
  note?: ReactNode
  /**
   * What it sets does not apply now: every shared control in it, `action` included, is unavailable, but for what stands in [`StaysOn`] and a
   * `DisclosureButton`, which only opens a detail; and its rows' words are dimmed. Title, note and errors are not, so the note can say why.
   */
  off?: boolean
  /** The rows; each child is parted from the one above it by a line. */
  children: ReactNode
}

export function SettingsGroup({ title, action, note, off = false, children, testId, className, ...rest }: SettingsGroupProps) {
  const titleId = useId()
  const titled = hasContent(title)
  return (
    <section
      {...rest}
      aria-labelledby={titled ? titleId : rest['aria-labelledby']}
      data-testid={testId}
      data-off={off ? '' : undefined}
      className={cn('ui-settings-group', className)}
    >
      <GroupOffContext value={off}>
        {(titled || hasContent(action)) && (
          <div className="ui-settings-head">
            {titled ? <h3 id={titleId}>{title}</h3> : <span />}
            {action}
          </div>
        )}
        {hasContent(children) && <div className="ui-settings-card">{children}</div>}
        {hasContent(note) && <div className="ui-settings-note">{note}</div>}
      </GroupOffContext>
    </section>
  )
}

/** Controls that stay usable in a group or row that is `off` (a row's ⋮ menu). The words around them are dimmed all the same. */
export function StaysOn({ children }: { children: ReactNode }) {
  return <GroupOffContext value={false}>{children}</GroupOffContext>
}

/** What a row's control is tied to: `aria-labelledby={nameId}`, `aria-describedby={descriptionId}` (absent when the row has no description). */
export interface SettingsRowIds {
  nameId: string
  descriptionId: string | undefined
}

type WithIds = ReactNode | ((ids: SettingsRowIds) => ReactNode)

/** A field under a row's text. ★All its text stands above it, and only what is wrong under it★ (ADR-0606, ui-rules R47). */
export interface SettingsRowField {
  /** Before it on its line; above it where the line is too narrow for both. */
  label: ReactNode
  /** What to do with it: the last line of the row's description. */
  help: ReactNode
  /** What is wrong with the value. */
  error?: ReactNode
  /** In px, for a short value (a port); default = as wide as the row. */
  width?: number
  /** The field's own; the help line and the error carry it with `-help` / `-error` added. */
  testId?: string
  /** Draws the field, which takes all of `props`: the label is its name, the help line and the error describe it. */
  input: (props: { id: string; 'aria-describedby': string; invalid: boolean }) => ReactNode
}

export interface SettingsRowProps extends Omit<HTMLAttributes<HTMLDivElement>, 'children'>, Marked {
  name: ReactNode
  /** `''` = given but empty now: the row keeps the least height of one with a description. `undefined`, `null`, `false` = it has none. */
  description?: ReactNode
  /** At the right end; in a row with a `field` on the line of the name, however narrow the row is. As a function it gets the row's ids — a switch or a field has no name of its own, so it needs them. */
  control?: WithIds
  /** The value that goes with the row's control. */
  field?: SettingsRowField
  /** Under the description, inside the row: a notice line. */
  children?: WithIds
  /** The last change was refused or got no answer. */
  error?: ReactNode
  /** As [`SettingsGroupProps.off`], for this row alone. */
  off?: boolean
}

export function SettingsRow({ name, description, control, field, children, error, off = false, testId, className, ...rest }: SettingsRowProps) {
  const base = useId()
  const groupOff = useContext(GroupOffContext)
  const nameId = `${base}-name`
  const described = hasContent(description)
  const ids: SettingsRowIds = { nameId, descriptionId: described ? `${base}-description` : undefined }
  const shown = (node: WithIds) => (typeof node === 'function' ? node(ids) : node)
  const extra = shown(children)
  const controls = shown(control)
  const fieldId = `${base}-field`
  const nameBox = (
    <div id={nameId} className="ui-settings-name">
      {name}
    </div>
  )
  const controlBox = hasContent(controls) && <div className="ui-settings-control">{controls}</div>
  return (
    <div
      {...rest}
      data-testid={testId}
      data-off={off ? '' : undefined}
      data-described={described || description === '' || field ? '' : undefined}
      className={cn('ui-settings-row', className)}
    >
      <GroupOffContext value={groupOff || off}>
        <div className="ui-settings-text">
          {field ? (
            <div className="ui-settings-first-line">
              {nameBox}
              {controlBox}
            </div>
          ) : (
            nameBox
          )}
          {described && (
            <div id={ids.descriptionId} className="ui-settings-description">
              {description}
            </div>
          )}
          {field && (
            <>
              <div id={`${fieldId}-help`} className="ui-settings-description" data-testid={field.testId && `${field.testId}-help`}>
                {field.help}
              </div>
              <RowField {...field} id={fieldId} />
            </>
          )}
          {hasContent(extra) && <div className="ui-settings-extra">{extra}</div>}
          {hasContent(error) && (
            <div role="alert" className="ui-settings-error" data-testid={testId && `${testId}-error`}>
              {error}
            </div>
          )}
        </div>
        {!field && controlBox}
      </GroupOffContext>
    </div>
  )
}

function RowField({ id, label, error, width, testId, input }: SettingsRowField & { id: string }) {
  const wrong = hasContent(error)
  const errorId = `${id}-error`
  return (
    <>
      <div className="ui-settings-field">
        <label htmlFor={id} className="ui-settings-field-label">
          {label}
        </label>
        <div className="ui-settings-field-input" style={width === undefined ? undefined : { flex: `0 1 ${width}px` }}>
          {input({ id, 'aria-describedby': `${id}-help${wrong ? ` ${errorId}` : ''}`, invalid: wrong })}
        </div>
      </div>
      {wrong && (
        <FieldError role="alert" id={errorId} data-testid={testId && `${testId}-error`}>
          {error}
        </FieldError>
      )}
    </>
  )
}

export interface SettingsTabEntry {
  id: string
  title: ReactNode
  /** Listed but not openable. */
  disabled?: boolean
  /** A small line under the title ("Coming soon"). */
  note?: ReactNode
}

/** The list of settings tabs at the left. The panel is the caller's: `id={panelId}`, `role="tabpanel"`, `aria-labelledby={tabId(selected)}`. */
export function SettingsTabs({
  label,
  tabs,
  selected,
  onSelect,
  tabId,
  panelId,
}: {
  label: string
  tabs: SettingsTabEntry[]
  /** `undefined` = none is shown. */
  selected: string | undefined
  /** Called for a press on any openable tab, the selected one too. */
  onSelect: (id: string) => void
  tabId: (id: string) => string
  panelId: string
}) {
  return (
    <div role="tablist" aria-orientation="vertical" aria-label={label} className="ui-settings-tabs">
      {tabs.map(tab => {
        const isSelected = tab.id === selected && !tab.disabled
        return (
          <button
            key={tab.id}
            type="button"
            role="tab"
            id={tabId(tab.id)}
            data-settings-tab={tab.id}
            aria-selected={isSelected}
            // Only the selected tab's panel is in the page, so only that tab points at it.
            aria-controls={isSelected ? panelId : undefined}
            disabled={tab.disabled}
            className={cn('ui-press ui-settings-tab', isSelected && 'row-selected')}
            onClick={() => onSelect(tab.id)}
          >
            <span>{tab.title}</span>
            {hasContent(tab.note) && <small>{tab.note}</small>}
          </button>
        )
      })}
    </div>
  )
}
