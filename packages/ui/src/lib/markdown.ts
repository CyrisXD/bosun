// Markdown for chat text: tables, code with highlighting, Mermaid diagrams. Output is sanitised.
import DOMPurify from 'dompurify'
import hljs from 'highlight.js/lib/common'
import MarkdownIt, { type MarkdownIt as Md, type RendererRule } from 'markdown-it'

const md: Md = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: true,
  highlight(code, lang): string {
    if (lang === 'mermaid') return `<pre class="mermaid-src">${md.utils.escapeHtml(code)}</pre>`
    const body = lang && hljs.getLanguage(lang) ? hljs.highlight(code, { language: lang }).value : md.utils.escapeHtml(code)
    return `<pre class="code"><code>${body}</code></pre>`
  },
})

// Links open in the system browser (the main process handles window.open).
const defaultLink: RendererRule = md.renderer.rules.link_open ?? ((tokens, idx, options, _env, self) => self.renderToken(tokens, idx, options))
md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
  tokens[idx]!.attrSet('target', '_blank')
  tokens[idx]!.attrSet('rel', 'noreferrer')
  return defaultLink(tokens, idx, options, env, self)
}

// A picture in text is shown as a link, never loaded on its own: loading it would tell its site
// whatever the agent put in its address, past the walls around a sandboxed agent's network.
// Pictures an agent means to show come as image blocks.
md.renderer.rules.image = (tokens, idx) => {
  const t = tokens[idx]!
  const src = String(t.attrGet('src') ?? '')
  const alt = t.content || 'picture'
  if (/^data:image\/(png|jpe?g|gif|webp);/i.test(src)) return `<img src="${md.utils.escapeHtml(src)}" alt="${md.utils.escapeHtml(alt)}">`
  return `<a href="${md.utils.escapeHtml(src)}" target="_blank" rel="noreferrer">${md.utils.escapeHtml(alt)}</a>`
}

const cache = new Map<string, string>()

export function renderMarkdown(text: string): string {
  const hit = cache.get(text)
  if (hit !== undefined) return hit
  const html = DOMPurify.sanitize(md.render(text), { ADD_ATTR: ['target'] })
  if (text.length < 20_000) {
    if (cache.size > 800) cache.clear()
    cache.set(text, html)
  }
  return html
}

/** A diagram whose source names a picture to load (`img:` on a node, an `<img>` in a label):
 * Mermaid fetches it at once, address and all, which chat text must never do by itself. Such a
 * diagram stays as its source. */
export function fetchesPictures(source: string): boolean {
  return /\bimg\s*:/i.test(source) || /<\s*img\b/i.test(source)
}

let mermaidReady: Promise<typeof import('mermaid').default> | null = null
let mermaidCount = 0

/** Turn `<pre class="mermaid-src">` blocks under `root` into diagrams. Mermaid loads on first use. */
export async function renderMermaid(root: HTMLElement, dark: boolean): Promise<void> {
  const blocks = root.querySelectorAll<HTMLElement>('pre.mermaid-src')
  if (!blocks.length) return
  mermaidReady ??= import('mermaid').then((m) => m.default)
  const mermaid = await mermaidReady
  mermaid.initialize({ startOnLoad: false, theme: dark ? 'dark' : 'neutral', securityLevel: 'strict' })
  for (const el of blocks) {
    try {
      if (fetchesPictures(el.textContent ?? '')) throw new Error('a diagram may not load pictures')
      const { svg } = await mermaid.render(`mmd${++mermaidCount}`, el.textContent ?? '')
      const box = document.createElement('div')
      box.className = 'mermaid-out'
      box.innerHTML = svg
      el.replaceWith(box)
    } catch {
      el.className = 'code'
    }
  }
}
