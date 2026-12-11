// The front matter of a markdown file as the detail pane shows it (PRD SD33): the raw YAML in its own box above the rendered
//   body. The split mirrors the library's own (`split_front_matter`, `crates/engram-dashboard-asset-library/src/format/frontmatter.rs`),
//   so the box holds what the daemon reads as the front matter.

export interface FrontMatterSplit {
  /** The text between the fences, raw. */
  yaml: string
  /** Everything after the closing fence's line. */
  body: string
}

// Rust's `trim` leaves U+FEFF, so a leading BOM hides the fence there; JavaScript's `trim` strips it, hence the extra check.
function isFence(line: string): boolean {
  return line.trim() === '---' && !line.includes('\uFEFF')
}

/** `null` = no opening fence on the first line, no closing fence, or nothing between them. */
export function splitFrontMatter(text: string): FrontMatterSplit | null {
  const lines = text.split(/(?<=\n)/)
  if (lines.length === 0 || !isFence(lines[0])) return null
  const start = lines[0].length
  let offset = start
  for (const line of lines.slice(1)) {
    if (isFence(line)) {
      if (offset === start) return null
      return { yaml: text.slice(start, offset), body: text.slice(offset + line.length) }
    }
    offset += line.length
  }
  return null
}
