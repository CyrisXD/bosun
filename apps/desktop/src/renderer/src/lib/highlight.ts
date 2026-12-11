// Syntax colours for diffs, with shiki. The highlighter, its two themes and each language's
// grammar are loaded the first time they are needed.
import type { HighlighterCore } from 'shiki/core'
import type { Token } from '@bosun/ui/lib/diff'

const THEMES = { dark: 'github-dark-default', light: 'github-light-default' } as const
let core: Promise<HighlighterCore> | null = null
const langs = new Map<string, Promise<boolean>>()

function highlighter(): Promise<HighlighterCore> {
  core ??= (async () => {
    const [{ createHighlighterCore }, { createJavaScriptRegexEngine }, dark, light] = await Promise.all([
      import('shiki/core'),
      import('shiki/engine/javascript'),
      import('shiki/themes/github-dark-default.mjs'),
      import('shiki/themes/github-light-default.mjs'),
    ])
    return createHighlighterCore({ themes: [dark.default, light.default], langs: [], engine: createJavaScriptRegexEngine({ forgiving: true }) })
  })()
  return core
}

async function ready(lang: string): Promise<boolean> {
  let known = langs.get(lang)
  if (!known) {
    known = (async () => {
      const { bundledLanguages } = await import('shiki/langs')
      const load = (bundledLanguages as Record<string, (() => Promise<unknown>) | undefined>)[lang]
      if (!load) return false
      await (await highlighter()).loadLanguage(load as never)
      return true
    })().catch(() => false)
    langs.set(lang, known)
  }
  return known
}

/** Colour some code: one list of tokens per line. `null` when the language is not known. */
export async function tokenize(code: string, lang: string, theme: 'dark' | 'light'): Promise<Token[][] | null> {
  if (!lang || !(await ready(lang))) return null
  try {
    const lines = (await highlighter()).codeToTokensBase(code, { lang, theme: THEMES[theme] })
    return lines.map((line) => line.map((t) => ({ content: t.content, color: t.color })))
  } catch {
    return null
  }
}
