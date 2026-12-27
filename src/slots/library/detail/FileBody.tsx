// One file's text in the detail body, read-only, drawn by what it is (PRD R15): markdown through the chat renderer as untrusted
//   content (a library file — links inert, images as alt text) with its
//   front matter raw in a grey box above (SD33); a file that does not read as its kind as raw text with ⛔ in the gutter of the
//   failing line and no problem text (SD27 — the problem list says it); not text = its size and "Open in editor"; past the 64 KB
//   cut, the start and "Open in editor".

import { TextLink } from '../../../components/ui/Button'
import { Markdown } from '../../../components/slot/chat/Markdown'
import type { FileTextRow } from '../../../api/busTypes'
import { t } from '../../../i18n'
import { formatSize } from './detailWords'
import { splitFrontMatter } from './frontMatter'

const CODE_BOX_STYLE = {
  background: 'var(--surface-elevated)',
  border: '1px solid var(--border)',
  fontFamily: 'var(--font-code)',
} as const

export function FileBody({
  text,
  markdown,
  onOpen,
}: {
  text: FileTextRow
  /** Draw it as markdown — an instruction, a skill's `SKILL.md`, a `.md` file of a skill. */
  markdown: boolean
  /** "Open in editor"; `null` = the file has no place the OS may open (the read answered no `open`). */
  onOpen: (() => void) | null
}) {
  const openButton = onOpen ? <TextLink onClick={onOpen}>{t('libraryDetail.openInEditor')}</TextLink> : null
  if (text.text == null) {
    return (
      <div className="flex flex-col items-start gap-1">
        <p>{t('libraryDetail.notText', { size: formatSize(text.size) })}</p>
        {openButton}
      </div>
    )
  }
  let content
  if (text.problem) {
    content = <RawText text={text.text} markLine={text.problem_past_cut ? null : (text.problem.line ?? null)} />
  } else if (markdown) {
    content = <MarkdownText text={text.text} />
  } else {
    content = <RawText text={text.text} markLine={null} />
  }
  return (
    <div className="flex flex-col gap-1">
      {content}
      {text.truncated ? (
        <div className="flex items-center gap-2">
          <span className="text-muted">{t('libraryDetail.truncated')}</span>
          {openButton}
        </div>
      ) : null}
    </div>
  )
}

function MarkdownText({ text }: { text: string }) {
  const split = splitFrontMatter(text)
  return (
    <>
      {split ? (
        <pre aria-label={t('libraryDetail.frontMatter')} data-front-matter="" className="m-0 overflow-auto rounded-[var(--radius-control)] px-2 py-1.5 whitespace-pre-wrap" style={CODE_BOX_STYLE}>
          {split.yaml}
        </pre>
      ) : null}
      <Markdown markdown={split ? split.body : text} untrusted />
    </>
  )
}

/** The text as it is; `markLine` (1-based) gets ⛔ in the gutter. */
function RawText({ text, markLine }: { text: string; markLine: number | null }) {
  if (markLine === null) {
    return (
      <pre data-raw-text="" className="whitespace-pre-wrap break-words" style={{ fontFamily: CODE_BOX_STYLE.fontFamily }}>
        {text}
      </pre>
    )
  }
  const lines = text.split('\n').map(line => (line.endsWith('\r') ? line.slice(0, -1) : line))
  return (
    <div data-raw-text="" style={{ fontFamily: CODE_BOX_STYLE.fontFamily }}>
      {lines.map((line, i) => {
        const marked = i + 1 === markLine
        return (
          <div key={i} className="flex" {...(marked ? { 'data-problem-line': String(markLine) } : {})}>
            <span className="w-4 shrink-0 select-none text-center">
              {marked ? (
                <span role="img" aria-label={t('libraryDetail.problemLine')} title={t('libraryDetail.problemLine')}>
                  ⛔
                </span>
              ) : null}
            </span>
            <span className="min-w-0 whitespace-pre-wrap break-words">{line}</span>
          </div>
        )
      })}
    </div>
  )
}
