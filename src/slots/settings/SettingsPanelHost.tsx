// ADR-0512 · ADR-0548 decision 4: what every settings panel stands in (`SettingsSlot`) — its wait scope and its registration with the in-page leave
//   seam (`leaveCheck.ts`), so no panel can send a value a person's leave does not wait for.
// ★A send joins by its hook★: `useDaemonWait` puts its runs into the scope, and `useSettingSend` is one plus its typed values
//   (`useLeaveControl`). A panel sends through one of the two, never past them. A hook in the component that renders this host is not in it.

import { createContext, useContext, useEffect, useState, type ReactNode } from 'react'

import { WaitScope, WaitScopeProvider } from '../../components/ui/daemonWait'
import { leaveWaitsFor, register } from './leaveCheck'

/** A settings control as a leave sees it. */
export interface LeaveControl {
  /** Sends what is typed and not sent yet. */
  commit(): void
  /** A typed value the daemon does not have. */
  pending(): boolean
}

const PanelControls = createContext<Set<LeaveControl> | null>(null)

/** Puts `control` — one object for the caller's whole mount — into the panel around it; outside a panel it does nothing. */
export function useLeaveControl(control: LeaveControl): void {
  const controls = useContext(PanelControls)
  useEffect(() => {
    controls?.add(control)
    return () => {
      controls?.delete(control)
    }
  }, [controls, control])
}

/** One panel: mount a new one (`key`) for another panel, so the leave of the old one ends with it. */
export function SettingsPanelHost({ slotId, children }: { slotId: string; children: ReactNode }) {
  const [scope] = useState(() => new WaitScope(leaveWaitsFor))
  const [controls] = useState(() => new Set<LeaveControl>())
  useEffect(
    () =>
      register(slotId, {
        commit: () => controls.forEach(control => control.commit()),
        hasPendingEdits: () => [...controls].some(control => control.pending()),
        inFlight: () => scope.inFlight(),
      }),
    [slotId, scope, controls],
  )
  return (
    <WaitScopeProvider scope={scope}>
      <PanelControls.Provider value={controls}>{children}</PanelControls.Provider>
    </WaitScopeProvider>
  )
}
