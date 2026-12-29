// Who refers to a library item, as a `CONFLICT` plan of the daemon names them (`DeletePlan` in the asset-library crate — a rename that takes
//   something away and a delete answer the same shape): the plan read from the answer, and the block a question draws of it.
// ADR-0520

import { t } from '../../../i18n'
import { escapeControls } from '../../../lib/launchText'
import { samePath } from '../../../lib/libraryPath'

export interface ReferrerPlan {
  /** Library paths of the preset files. */
  presets: string[]
  /** Names of the agents that attach it. */
  agents: string[]
  /** Names of the agents whose Default slot is on, when the default preset goes: they keep naming its path, whatever the answer. */
  defaultSlot: string[]
  /**
   * "Preset attached to new agents" means a preset that goes: it names it ('set' — only a delete tells it, a rename takes that reference
   * along), or it is not set and means the default preset ('unset').
   */
  newAgentPreset: 'set' | 'unset' | null
  /** What that setting means once the references are removed; `null` = it stays as it is, also where it names that very preset already. */
  newAgentPresetResetsTo: string | null
  /** The built-in files that stop working until they are back. */
  roles: ('priming' | 'default-settings')[]
}

function records(value: unknown): Record<string, unknown>[] {
  return Array.isArray(value) ? value.filter((v): v is Record<string, unknown> => typeof v === 'object' && v !== null) : []
}

function names(value: unknown): string[] {
  return records(value).map(agent => (typeof agent.name === 'string' ? agent.name : String(agent.id)))
}

/** The answer's `plan` object. */
export function readReferrerPlan(plan: Record<string, unknown>): ReferrerPlan {
  const [named] = records([plan.new_agent_preset])
  const resetsTo = typeof named?.detach_resets_to === 'string' ? named.detach_resets_to : null
  return {
    presets: Array.isArray(plan.presets) ? plan.presets.filter((p): p is string => typeof p === 'string') : [],
    agents: names(plan.agents),
    defaultSlot: names(plan.default_slot),
    newAgentPreset: named !== undefined ? 'set' : plan.new_agent_preset_unset === true ? 'unset' : null,
    newAgentPresetResetsTo: resetsTo !== null && typeof named.path === 'string' && samePath(named.path, resetsTo) ? null : resetsTo,
    roles: records(plan.roles)
      .map(row => row.role)
      .filter((role): role is ReferrerPlan['roles'][number] => role === 'priming' || role === 'default-settings'),
  }
}

/** How many referrers [`ReferrerRows`] lists. */
export function referrerCount(plan: ReferrerPlan): number {
  return plan.presets.length + plan.agents.length + plan.defaultSlot.length + (plan.newAgentPreset !== null ? 1 : 0)
}

/** PRD R18: every referrer in a row of its own, under what it is. The roles are the caller's (`roleLine`). */
export function ReferrerRows({ plan }: { plan: ReferrerPlan }) {
  const slots = plan.defaultSlot.length
  const groups = [
    { id: 'presets', title: t('libraryDetail.presets', { n: String(plan.presets.length) }), rows: plan.presets },
    { id: 'agents', title: t('libraryDetail.agents', { n: String(plan.agents.length) }), rows: plan.agents },
    {
      id: 'default-slot',
      title: slots === 1 ? t('libraryList.defaultSlotOfOne') : t('libraryList.defaultSlotOf', { n: String(slots) }),
      rows: plan.defaultSlot,
    },
  ].filter(group => group.rows.length > 0)
  return (
    <>
      {groups.map(group => (
        <div key={group.id}>
          <div style={{ fontWeight: 600 }}>{group.title}</div>
          <ul className="m-0 list-none p-0">
            {group.rows.map((row, i) => (
              // Two agents can share a name.
              <li key={i} className="wrap-anywhere">
                {escapeControls(row)}
              </li>
            ))}
          </ul>
        </div>
      ))}
      {plan.newAgentPreset !== null && (
        <div style={{ fontWeight: 600 }}>{t(plan.newAgentPreset === 'set' ? 'settings.newAgentPreset' : 'libraryList.newAgentPresetUnset')}</div>
      )}
    </>
  )
}

/** The block of one item's referrers; nothing without one. */
export function ReferrerList({ plan }: { plan: ReferrerPlan }) {
  if (referrerCount(plan) === 0) return null
  return (
    <div data-testid="library-referrers" className="ui-dialog-block flex max-h-[160px] flex-col gap-2 overflow-y-auto">
      <ReferrerRows plan={plan} />
    </div>
  )
}

/** What stops working while the file of `role` is not at its place. */
export function roleLine(role: ReferrerPlan['roles'][number]): string {
  return role === 'priming' ? t('libraryList.rolePriming') : t('libraryList.roleDefaultSettings')
}
