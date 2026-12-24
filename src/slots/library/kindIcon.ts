// The icon of a library item by its kind — shared by the tree, the list and the detail header.
// ADR-0420

import { FileCode, FileQuestionMark, FileText, Folder, FolderCog, Layers, SlidersHorizontal, Webhook } from 'lucide-react'
import type { LucideIcon } from 'lucide-react'

import type { LibraryKind } from '../../api/busTypes'

/** A list row's kind, a plain folder, or `null` — a row the daemon gave no kind (a broken file, a folder behind a link). */
export type LibraryItemKind = LibraryKind | 'Folder' | null

const ICONS: Record<LibraryKind | 'Folder', LucideIcon> = {
  Folder,
  Instruction: FileText,
  Skill: FolderCog,
  // A skill's `SKILL.md` and a hook's `hooks.json` are files inside the folder that stands for them.
  SkillFile: FileText,
  Hook: Webhook,
  HookFile: FileCode,
  Settings: SlidersHorizontal,
  Preset: Layers,
}

export function kindIcon(kind: LibraryItemKind | undefined): LucideIcon {
  return kind ? ICONS[kind] : FileQuestionMark
}
