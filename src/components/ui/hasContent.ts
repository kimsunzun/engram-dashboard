import { Children, type ReactNode } from 'react'

/** Whether `node` draws anything: `cond && <X/>` and `''` do not, so a part leaves out the box around them. An element that renders nothing counts as content. */
export function hasContent(node: ReactNode): boolean {
  return Children.toArray(node).some(child => child !== '')
}
