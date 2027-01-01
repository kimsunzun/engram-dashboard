// The slot contents whose pop-out has the compact title row while it shows nothing else, each with the icon before its title.
// ADR-0594, ADR-0599

import { Network, type LucideIcon } from 'lucide-react'

import type { SlotContent } from '../../../api/layoutTypes'

const ICONS: Partial<Record<SlotContent['type'], LucideIcon>> = { reference_graph: Network }

/** `null` = the full row. */
export function compactIconOf(content: SlotContent['type'] | null): LucideIcon | null {
  return content === null ? null : (ICONS[content] ?? null)
}
