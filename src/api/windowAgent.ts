// `window.__ENGRAM_AGENT__`: the page's agent client as a script in the page gets it (cdp, an agent that drives the page). It is the client itself but for one
//   thing: the screen of a plain terminal is not read and nothing is typed into it. An agent opens, closes and lists terminals, no more.
// ★It keeps an honest agent out and is no wall★: a script in the page can do what the page can. The slots use the client itself.
// ADR-0603 decision 7

import type { AgentClient } from './agentClient'

/** What reads a stream or writes into one, by id. */
const READS_OR_TYPES = {
  getSnapshot: (args: unknown[]) => args[0],
  writeStdin: (args: unknown[]) => args[0],
  subscribeOutput: (args: unknown[]) => args[1],
} satisfies Partial<Record<keyof AgentClient, (args: unknown[]) => unknown>>

const isGuarded = (key: string | symbol): key is keyof typeof READS_OR_TYPES => Object.prototype.hasOwnProperty.call(READS_OR_TYPES, key)

/** `isTerminal` = the id is a plain terminal's. */
export function agentForWindow(client: AgentClient, isTerminal: (id: string) => boolean): AgentClient {
  return new Proxy(client, {
    // The client's methods keep their own `this`: one that ran on the proxy would write its state there.
    get(target, key) {
      const value: unknown = Reflect.get(target, key, target)
      if (typeof value !== 'function') return value
      if (!isGuarded(key)) return value.bind(target)
      return (...args: unknown[]) => {
        const id = READS_OR_TYPES[key](args)
        if (typeof id === 'string' && isTerminal(id)) {
          return Promise.reject(
            new Error(`${id} is a plain terminal: no agent reads its screen or types into it. Ask the person, or run the command yourself`),
          )
        }
        return value.apply(target, args)
      }
    },
  })
}
