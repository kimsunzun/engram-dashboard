// Chat markdown renderer — our own implementation (benchmark = Claude Code VSCode extension look, pixels adjusted later). Callers: the assistant body (trusted content — StructuredTextView) and library file bodies in the library detail pane (untrusted — any file in a mount; `untrusted` set). Untrusted markdown draws links as plain text (a click cannot navigate the app webview — the app sets no CSP) and images as their alt text (no remote fetch on display); raw HTML is never rendered (no rehype-raw), and KaTeX keeps `trust` off. Tool IN/OUT and escape-hatch json are untrusted text, drawn by StructuredTextView only as a literal <pre> (InertCode). No custom remark plugin for bare URL autolinks — remark-gfm already handles them.
import type { ComponentProps, HTMLAttributes } from 'react'
import { memo, useCallback, useRef } from 'react'
import ReactMarkdown, { type Components, type Options as MarkdownOptions } from 'react-markdown'
import rehypeHighlight, { type Options } from 'rehype-highlight'
import rehypeKatex from 'rehype-katex'
import remarkGfm from 'remark-gfm'
import remarkMath from 'remark-math'

import { CopyButton } from './CopyButton'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import './chat.css'
import 'katex/dist/katex.min.css'

// A zero-width character (U+200B/200C/200D/2060/FEFF) leaking in the stream right before a ``` fence defeats micromark (a fence opener must be "0–3 spaces + backticks" and zero-width is non-whitespace), so two ``` parse as an inline code-span pair and the code block collapses into a paragraph. Zero-width has no meaning in trusted content, so removing it before parsing is safe. (Written with \u escapes — a literal zero-width in the source risks invisible edits.)
const ZERO_WIDTH_RE = /[\u200B\u200C\u200D\u2060\uFEFF]/g
const stripZeroWidth = (text: string): string => text.replace(ZERO_WIDTH_RE, '')

// rehype-highlight recognizes only registered language names; dotted language names are handled defensively for a stream that passes a file name as the language.
function normalizeCodeLang() {
  return (tree: unknown) => {
    const visit = (node: any): void => {
      if (node && typeof node === 'object') {
        if (node.type === 'code') {
          if (!node.lang) node.lang = 'javascript'
          else if (typeof node.lang === 'string' && node.lang.includes('.'))
            node.lang = node.lang.split('.').slice(-1)[0]
        }
        if (Array.isArray(node.children)) node.children.forEach(visit)
      }
    }
    visit(tree)
  }
}

function PreBlock({ children, ...preProps }: HTMLAttributes<HTMLPreElement>) {
  // ADR-0373: below `Markdown`'s memo boundary with `t()` text — re-render on a language change.
  useLanguage()
  const preRef = useRef<HTMLPreElement>(null)
  const getText = useCallback(() => {
    const el = preRef.current
    if (!el) return null
    const code = el.querySelector('code')
    return code ? code.textContent : el.textContent
  }, [])
  return (
    <div className="group relative">
      <pre {...preProps} ref={preRef}>
        {children}
      </pre>
      <CopyButton getText={getText} label={t('common.codeCopy')} />
    </div>
  )
}

/** A table in a box of its own that scrolls sideways (`chat.css`): the chat's message row cuts off what is wider than the slot. */
function TableBlock({ children }: ComponentProps<'table'>) {
  return (
    <div className="chat-table">
      <table>{children}</table>
    </div>
  )
}

interface MarkdownProps {
  markdown?: string
  /** Content not from the assistant (a library file): links drawn as plain text, images as their alt text. */
  untrusted?: boolean
}

const REMARK_PLUGINS: MarkdownOptions['remarkPlugins'] = [[remarkGfm, { singleTilde: false }], remarkMath, normalizeCodeLang]
const REHYPE_PLUGINS: MarkdownOptions['rehypePlugins'] = [rehypeKatex, [rehypeHighlight as any, {} as Options]]

/** Module level on purpose: each function is an element type, so one made during render would remount every code block and table on each parse. */
const TRUSTED_COMPONENTS: Components = {
  pre: PreBlock,
  table: TableBlock,
  code: (props: ComponentProps<'code'>) => <code {...props} />,
}

/** The untrusted-content overrides: nothing in the document can navigate the webview or fetch a resource. */
const UNTRUSTED_COMPONENTS: Components = {
  ...TRUSTED_COMPONENTS,
  a: ({ children }: ComponentProps<'a'>) => <span data-inert-link="">{children}</span>,
  img: ({ alt }: ComponentProps<'img'>) => (alt ? <span data-inert-image="">{alt}</span> : null),
}

/**
 * Renders the whole markdown document as one <ReactMarkdown> (no block splitting — a split would collapse a uniformly indented document into a single code token).
 * Memoized: a render parses the whole document, so a conversation update must not parse the answers whose text stayed the same.
 * A code block or table keeps its DOM node and state (scroll, copied mark) when the text changes, so a caller that can draw another document at the same position keys it by document.
 */
export const Markdown = memo(function Markdown({ markdown, untrusted = false }: MarkdownProps) {
  const clean = markdown ? stripZeroWidth(markdown) : ''
  if (!clean) return null
  return (
    <div className="chat-markdown">
      <ReactMarkdown
        remarkPlugins={REMARK_PLUGINS}
        rehypePlugins={REHYPE_PLUGINS}
        components={untrusted ? UNTRUSTED_COMPONENTS : TRUSTED_COMPONENTS}
      >
        {clean}
      </ReactMarkdown>
    </div>
  )
})

export default Markdown
