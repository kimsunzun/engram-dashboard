// The reason code of a refusal: a daemon refusal carries it in `args.code` (`BusCommandError`), a shell local-OS refusal is
//   `{code, args}` itself (`LocalOsRefusal`).

import { BusCommandError } from '../api/agentClient'

/** The refusal's reason code; `null` = no code (a transport failure). */
export function reasonCode(e: unknown): string | null {
  if (e instanceof BusCommandError) {
    const code = e.args?.code
    return typeof code === 'string' ? code : e.code
  }
  if (e !== null && typeof e === 'object' && 'code' in e && typeof e.code === 'string') return e.code
  return null
}
