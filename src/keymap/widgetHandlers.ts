// ADR-0505: the widget-handler seam — keys that act on one widget instance (send this chat input, commit this rename, close this
//   popup) are registry commands without `help` (window-only), and the owning component provides the handler on its element while
//   mounted. A widget command's `when` holds only when a handler is found on the key target or its ancestors up to the matched area
//   element; with none, the row is skipped and the key flows on. Clicks keep calling the component's own functions.

import { register, type KeyContext } from '../commands/registry'

export type WidgetHandler = (ctx: KeyContext) => unknown

const handlers = new WeakMap<Element, Map<string, WidgetHandler>>()

/** Provides `handler` for `commandId` on `element` until the returned release is called (calling it again does nothing). */
export function provideWidgetHandler(element: Element, commandId: string, handler: WidgetHandler): () => void {
  let byCommand = handlers.get(element)
  if (byCommand === undefined) {
    byCommand = new Map()
    handlers.set(element, byCommand)
  }
  byCommand.set(commandId, handler)
  return () => {
    if (handlers.get(element)?.get(commandId) === handler) handlers.get(element)?.delete(commandId)
  }
}

/** The handler for `commandId` nearest the key target, searched from the target up to and including the matched area element. */
export function findWidgetHandler(commandId: string, ctx: Pick<KeyContext, 'target' | 'areaElement'>): WidgetHandler | undefined {
  for (let el: Element | null = ctx.target; el !== null; el = el.parentElement) {
    const handler = handlers.get(el)?.get(commandId)
    if (handler !== undefined) return handler
    if (el === ctx.areaElement) break
  }
  return undefined
}

/**
 * Registers a widget command. `fallback` = what the command acts on when no handler is found (`popup.close` alone has one); its
 * `when` holds when either finds something. Run without a key context (a click, `__engramCmd`), it throws — it acts on the widget a
 * key was pressed in.
 */
export function registerWidgetCommand(def: {
  id: string
  title: () => string
  oncePerPress?: true
  fallback?: (ctx: KeyContext) => WidgetHandler | undefined
}): void {
  const pick = (ctx: KeyContext): WidgetHandler | undefined => findWidgetHandler(def.id, ctx) ?? def.fallback?.(ctx)
  register({
    id: def.id,
    title: def.title,
    category: 'keymap',
    oncePerPress: def.oncePerPress,
    when: ctx => pick(ctx) !== undefined,
    run: (_args, context) => {
      const ctx = context?.key
      if (ctx === undefined) throw new Error(`[${def.id}] runs only from a key — it acts on the widget the key was pressed in`)
      const handler = pick(ctx)
      if (handler === undefined) throw new Error(`[${def.id}] no widget handles this key here`)
      return handler(ctx)
    },
  })
}
