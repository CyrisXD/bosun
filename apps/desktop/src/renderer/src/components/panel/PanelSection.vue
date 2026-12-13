<script setup lang="ts">
// One fold of the panel's Overview: a hairline above it, its title, what it is set to on the
// right (muted, so most of the time nobody has to open it), a chevron, then its rows 20 px from
// the panel's edge. Several can be open; which are open is remembered per kind of chat.
import { ChevronRight } from 'lucide-vue-next'
import { computed, nextTick, ref, watch } from 'vue'
import { app, defaultFolds, foldKind, toggleFold } from '../../store'

const props = defineProps<{ id: string; title: string; count?: number; summary?: string; warn?: boolean }>()
const open = computed(() => (app.folds[foldKind.value] ?? defaultFolds(foldKind.value)).includes(props.id))
/** ⌘F in the panel: a fold whose title and summary miss the words is hidden. */
const hidden = computed(() => {
  const q = app.panelFilter?.trim().toLowerCase()
  return !!q && !`${props.title} ${props.summary ?? ''}`.toLowerCase().includes(q)
})
const el = ref<HTMLElement>()

// Asked for from elsewhere ("Settings" in a menu, a link in another fold): bring it into view.
watch(
  () => app.focusFold,
  async (id) => {
    if (id !== props.id) return
    await nextTick()
    el.value?.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' })
    app.focusFold = ''
  },
  { immediate: true, flush: 'post' },
)
</script>

<template>
  <section v-show="!hidden" ref="el" class="scroll-mt-1 border-t border-border first:border-t-0" data-testid="panel-section" :data-section="id" :data-collapsed="!open">
    <div class="flex h-10 items-center gap-1 px-3">
      <h3 class="flex min-w-0 flex-1">
        <button
          type="button" class="group flex h-8 min-w-0 flex-1 items-center gap-2 rounded-md px-2 text-left text-[13px] font-medium hover:bg-secondary/60 focus-visible:bg-secondary/60 focus-visible:outline-none"
          :aria-expanded="open" data-testid="panel-section-toggle" @click="toggleFold(id)">
          <span class="shrink-0">{{ title }}</span>
          <span v-if="count" class="shrink-0 font-normal text-muted-foreground tabular-nums">{{ count }}</span>
          <span class="ml-auto flex min-w-0 items-center gap-1.5">
            <span
              v-if="summary && !(open && $slots.actions)" class="min-w-0 truncate font-normal" :class="warn ? 'text-warning' : 'text-muted-foreground'"
              :title="summary" data-testid="fold-summary">{{ summary }}</span>
            <ChevronRight :size="13" class="shrink-0 text-faint-foreground transition-[rotate] duration-150 group-hover:text-muted-foreground" :class="open && 'rotate-90'" />
          </span>
        </button>
      </h3>
      <span v-if="open && $slots.actions" class="flex shrink-0 items-center gap-1 text-[13px] text-muted-foreground"><slot name="actions" /></span>
    </div>
    <!-- A settings list in a fold is plain rows on the fold's 20 px edge, not a framed card. -->
    <div v-if="open" class="px-3 pb-4 [&_.settings-empty]:border-0 [&_.settings-empty]:px-2 [&_.settings-list]:rounded-none [&_.settings-list]:border-0 [&_.settings-list>*]:px-2" data-testid="fold-body">
      <slot />
    </div>
  </section>
</template>
