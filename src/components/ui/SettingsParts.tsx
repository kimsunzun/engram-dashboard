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

/** A list in a card that others fill (what the network finds): two rows high whatever it holds, with its own scroll, so nothing below it moves. */
export function SettingsScrollList({ testId, children }: Marked & { children: ReactNode }) {
  return (
    <div className="ui-settings-scroll-list" data-testid={testId}>
      {children}
    </div>
  )
}

/** What a row's control is tied to: `aria-labelledby={nameId}`, `aria-describedby={descriptionId}` (absent when the row has no description). */
export interface SettingsRowIds {
  nameId: string
  descriptionId: string | undefined
}

type WithIds = ReactNode | ((ids: SettingsRowIds) => ReactNode)

export interface SettingsRowProps extends Omit<HTMLAttributes<HTMLDivElement>, 'children'>, Marked {
  name: ReactNode
  description?: ReactNode
  /** At the right end. As a function it gets the row's ids — a switch or a field has no name of its own, so it needs them. */
  control?: WithIds
  /** Under the description, inside the row: the field that belongs to the row's switch, a notice line. */
  children?: WithIds
  /** The last change was refused or got no answer. */
  error?: ReactNode
  /** As [`SettingsGroupProps.off`], for this row alone. */
  off?: boolean
}

export function SettingsRow({ name, description, control, children, error, off = false, testId, className, ...rest }: SettingsRowProps) {
  const base = useId()
  const groupOff = useContext(GroupOffContext)
  const nameId = `${base}-name`
  const described = hasContent(description)
  const ids: SettingsRowIds = { nameId, descriptionId: described ? `${base}-description` : undefined }
  const shown = (node: WithIds) => (typeof node === 'function' ? node(ids) : node)
  const extra = shown(children)
  const controls = shown(control)
  return (
    <div {...rest} data-testid={testId} data-off={off ? '' : undefined} className={cn('ui-settings-row', className)}>
      <GroupOffContext value={groupOff || off}>
        <div className="ui-settings-text">
          <div id={nameId} className="ui-settings-name">
            {name}
          </div>
          {described && (
            <div id={ids.descriptionId} className="ui-settings-description">
              {description}
            </div>
          )}
          {hasContent(extra) && <div className="ui-settings-extra">{extra}</div>}
          {hasContent(error) && (
            <div role="alert" className="ui-settings-error" data-testid={testId && `${testId}-error`}>
              {error}
            </div>
          )}
        </div>
        {hasContent(controls) && <div className="ui-settings-control">{controls}</div>}
      </GroupOffContext>
    </div>
  )
}

/**
 * A field under a row's description: its label at its left, and its help line below both, as wide as the row. The field takes `id` (the label is then
 * its name) and `aria-describedby={helpId}`.
 */
export function SettingsField({
  label,
  help,
  error,
  testId,
  children,
}: {
  label: ReactNode
  help: ReactNode
  /** What the value has to be, in place of the help line: the field keeps its width and takes `invalid`. */
  error?: ReactNode
  /** The field's own; the help line carries it with `-help` added. */
  testId?: string
  children: (ids: { id: string; helpId: string }) => ReactNode
}) {
  const id = useId()
  const helpId = `${id}-help`
  return (
    <>
      {/* On the baseline: a problem under the field makes it taller. */}
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <label htmlFor={id} className="ui-settings-field-label">
          {label}
        </label>
        {children({ id, helpId })}
      </div>
      {hasContent(error) ? (
        <FieldError role="alert" id={helpId} data-testid={testId && `${testId}-error`}>
          {error}
        </FieldError>
      ) : (
        <div id={helpId} className="ui-field-help" data-testid={testId && `${testId}-help`}>
          {help}
        </div>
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
