<script setup lang="ts">
// Chat text as markdown. Manages its own DOM so find-in-chat marks and Mermaid diagrams survive.
import { onMounted, ref, watch } from 'vue'
import { renderMarkdown, renderMermaid } from './lib/markdown'

const props = withDefaults(defineProps<{ text: string; streaming?: boolean; find?: string; dark?: boolean }>(), { dark: true })
const el = ref<HTMLElement>()

function mark(root: HTMLElement, query: string): void {
  const q = query.toLowerCase()
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
  const hits: { node: Text; at: number }[] = []
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const text = (n.nodeValue ?? '').toLowerCase()
    for (let at = text.indexOf(q); at >= 0; at = text.indexOf(q, at + q.length)) hits.push({ node: n as Text, at })
  }
  // Wrap from the end so earlier offsets stay valid.
  for (const { node, at } of hits.reverse()) {
    const range = document.createRange()
    range.setStart(node, at)
    range.setEnd(node, at + query.length)
    const m = document.createElement('mark')
    m.className = 'find'
    range.surroundContents(m)
  }
}

function draw(): void {
  const root = el.value
  if (!root) return
  root.innerHTML = renderMarkdown(props.text)
  if (props.find) mark(root, props.find)
  // Diagrams wait until the text has stopped changing.
  if (!props.streaming) void renderMermaid(root, props.dark)
}

onMounted(draw)
watch(() => [props.text, props.find, props.streaming, props.dark], draw)
</script>

<template>
  <div ref="el" class="md selectable" />
</template>
