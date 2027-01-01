import { useEffect, useState } from 'react'

/** `active` once it has held for `ms` — false again the moment it ends. */
export function useDelayedFlag(active: boolean, ms: number): boolean {
  const [shown, setShown] = useState(false)
  useEffect(() => {
    if (!active) {
      setShown(false)
      return
    }
    const timer = setTimeout(() => setShown(true), ms)
    return () => clearTimeout(timer)
  }, [active, ms])
  return shown
}
