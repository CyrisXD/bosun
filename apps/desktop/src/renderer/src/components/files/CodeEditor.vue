<script setup lang="ts">
// One file in CodeMirror 6: line numbers, the app's colours (the same GitHub palette Shiki uses
// for diffs), the language by the file's name (each grammar loads the first time it is needed),
// ⌘S to save, ⌘F to search in the file. Text from outside (a reload) replaces the document
// without moving the view more than it must.
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands'
import { HighlightStyle, type LanguageSupport, bracketMatching, indentOnInput, syntaxHighlighting } from '@codemirror/language'
import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search'
import { Compartment, EditorState } from '@codemirror/state'
import { EditorView, drawSelection, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from '@codemirror/view'
import { tags as t } from '@lezer/highlight'
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'

const props = defineProps<{ path: string; text: string }>()
const emit = defineEmits<{ change: [text: string]; save: [] }>()
const el = ref<HTMLElement>()
let view: EditorView | null = null
const language = new Compartment()

/** Syntax colours: the app's own CSS variables, set for each theme in the style below. */
const colours = HighlightStyle.define([
  { tag: [t.keyword, t.modifier, t.controlKeyword, t.operatorKeyword, t.definitionKeyword, t.moduleKeyword], color: 'var(--code-keyword)' },
  { tag: [t.string, t.special(t.string), t.regexp, t.character], color: 'var(--code-string)' },
  { tag: [t.comment, t.lineComment, t.blockComment, t.docComment], color: 'var(--code-comment)', fontStyle: 'italic' },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.className, t.macroName], color: 'var(--code-function)' },
  { tag: [t.number, t.bool, t.null, t.atom, t.constant(t.variableName), t.unit], color: 'var(--code-constant)' },
  { tag: [t.typeName, t.namespace, t.standard(t.variableName), t.self], color: 'var(--code-type)' },
  { tag: [t.tagName, t.angleBracket], color: 'var(--code-tag)' },
  { tag: [t.attributeName, t.propertyName], color: 'var(--code-property)' },
  { tag: [t.heading], color: 'var(--code-function)', fontWeight: '600' },
  { tag: [t.link, t.url], color: 'var(--link)', textDecoration: 'underline' },
  { tag: [t.emphasis], fontStyle: 'italic' },
  { tag: [t.strong], fontWeight: '600' },
  { tag: [t.invalid], color: 'var(--destructive)' },
])

const frame = EditorView.theme({
  '&': { height: '100%', fontSize: '12.5px', color: 'var(--foreground)', backgroundColor: 'transparent' },
  '&.cm-focused': { outline: 'none' },
  '.cm-scroller': { fontFamily: 'ui-monospace, "SF Mono", Menlo, monospace', lineHeight: '19px' },
  '.cm-content': { caretColor: 'var(--foreground)', padding: '8px 0' },
  '.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--foreground)' },
  '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, ::selection': { backgroundColor: 'var(--code-selection) !important' },
  '.cm-gutters': { backgroundColor: 'transparent', color: 'var(--faint-foreground)', border: 'none', paddingLeft: '8px' },
  '.cm-lineNumbers .cm-gutterElement': { padding: '0 10px 0 4px', minWidth: '32px' },
  '.cm-activeLine': { backgroundColor: 'var(--secondary)' },
  '.cm-activeLineGutter': { backgroundColor: 'transparent', color: 'var(--muted-foreground)' },
  '.cm-matchingBracket': { backgroundColor: 'var(--accent)', outline: '1px solid var(--input)' },
  '.cm-selectionMatch': { backgroundColor: 'var(--accent)' },
  '.cm-searchMatch': { backgroundColor: 'color-mix(in srgb, var(--warning) 28%, transparent)' },
  '.cm-searchMatch-selected': { backgroundColor: 'color-mix(in srgb, var(--warning) 50%, transparent)' },
  '.cm-panels': { backgroundColor: 'var(--popover)', color: 'var(--foreground)', borderColor: 'var(--border)' },
  '.cm-panels-top': { borderBottom: '1px solid var(--border)' },
  '.cm-panel.cm-search': { padding: '6px 8px', fontSize: '13px' },
  '.cm-panel.cm-search input, .cm-panel.cm-search button': { fontSize: '13px' },
  '.cm-textfield': { backgroundColor: 'transparent', border: '1px solid var(--input)', borderRadius: '6px', padding: '2px 6px' },
  '.cm-button': { backgroundImage: 'none', backgroundColor: 'var(--secondary)', border: 'none', borderRadius: '6px', color: 'var(--foreground)' },
})

/** The language for a file, by its name: loaded on first use. */
async function languageOf(path: string): Promise<LanguageSupport | null> {
  const name = path.split('/').pop()?.toLowerCase() ?? ''
  const ext = name.includes('.') ? name.split('.').pop()! : ''
  switch (ext) {
    case 'ts':
    case 'mts':
    case 'cts':
      return (await import('@codemirror/lang-javascript')).javascript({ typescript: true })
    case 'tsx':
      return (await import('@codemirror/lang-javascript')).javascript({ typescript: true, jsx: true })
    case 'js':
    case 'mjs':
    case 'cjs':
      return (await import('@codemirror/lang-javascript')).javascript()
    case 'jsx':
      return (await import('@codemirror/lang-javascript')).javascript({ jsx: true })
    case 'vue':
      return (await import('@codemirror/lang-vue')).vue()
    case 'rs':
      return (await import('@codemirror/lang-rust')).rust()
    case 'json':
    case 'jsonc':
      return (await import('@codemirror/lang-json')).json()
    case 'md':
    case 'markdown':
      return (await import('@codemirror/lang-markdown')).markdown()
    case 'css':
    case 'scss':
      return (await import('@codemirror/lang-css')).css()
    case 'html':
    case 'htm':
    case 'svg':
      return (await import('@codemirror/lang-html')).html()
    case 'py':
      return (await import('@codemirror/lang-python')).python()
    default:
      return null
  }
}

async function setLanguage(path: string): Promise<void> {
  const lang = await languageOf(path).catch(() => null)
  if (view && path === props.path) view.dispatch({ effects: language.reconfigure(lang ?? []) })
}

onMounted(() => {
  view = new EditorView({
    parent: el.value!,
    state: EditorState.create({
      doc: props.text,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        history(),
        drawSelection(),
        indentOnInput(),
        bracketMatching(),
        highlightActiveLine(),
        highlightSelectionMatches(),
        search({ top: true }),
        syntaxHighlighting(colours),
        language.of([]),
        frame,
        EditorState.tabSize.of(2),
        keymap.of([
          { key: 'Mod-s', preventDefault: true, run: () => (emit('save'), true) },
          ...defaultKeymap,
          ...historyKeymap,
          ...searchKeymap,
          indentWithTab,
        ]),
        EditorView.updateListener.of((u) => u.docChanged && emit('change', u.state.doc.toString())),
        EditorView.contentAttributes.of({ 'aria-label': `Editing ${props.path}`, 'data-testid': 'editor-content' }),
      ],
    }),
  })
  // Tests read and type through this.
  Object.assign(el.value!, { view })
  void setLanguage(props.path)
})
onBeforeUnmount(() => view?.destroy())

// The text changed from outside (a reload from disk): replace it, keeping the cursor where it can.
watch(
  () => props.text,
  (text) => {
    if (!view || text === view.state.doc.toString()) return
    const head = Math.min(view.state.selection.main.head, text.length)
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: { anchor: head } })
  },
)
defineExpose({ focus: () => view?.focus() })
</script>

<template>
  <div ref="el" class="code-editor selectable h-full min-h-0 overflow-hidden" data-testid="editor" :data-path="path" />
</template>

<style>
/* GitHub's default palettes, the same ones Shiki colours diffs with. */
.code-editor {
  --code-keyword: #ff7b72;
  --code-string: #a5d6ff;
  --code-comment: #8b949e;
  --code-function: #d2a8ff;
  --code-constant: #79c0ff;
  --code-type: #ffa657;
  --code-tag: #7ee787;
  --code-property: #79c0ff;
  --code-selection: rgb(56 139 253 / 0.3);
}
[data-theme='light'] .code-editor {
  --code-keyword: #cf222e;
  --code-string: #0a3069;
  --code-comment: #6e7781;
  --code-function: #8250df;
  --code-constant: #0550ae;
  --code-type: #953800;
  --code-tag: #116329;
  --code-property: #0550ae;
  --code-selection: rgb(84 174 255 / 0.3);
}
</style>
