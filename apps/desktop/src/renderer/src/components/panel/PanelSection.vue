<script setup lang="ts">
// One fold of the panel: a card with an icon, its title and, while folded, one muted line on what
// it is set to, so most of the time nobody has to open it. A click opens it in place and folds the
// one that was open (an accordion); which one is open is remembered per kind of chat. The open
// card steps up a surface and its icon takes the bot's colour (`--fold-tint`, set by the page).
import { ChevronDown } from 'lucide-vue-next'
import { type Component, computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { NO_FOLD, app, defaultFolds, drawnFolds, foldKind, toggleFold } from '../../store'

const props = defineProps<{ id: string; title: string; icon?: Component; count?: number; summary?: string; warn?: boolean; openByDefault?: boolean }>()
/** The remembered (or default) fold is open. `openByDefault` opens this one instead while that
 * fold is not drawn here, unless the owner folded everything. */
const open = computed(() => {
  const chosen = app.folds[foldKind.value] ?? defaultFolds(foldKind.value)
  if (chosen.includes(props.id)) return true
  return !!props.openByDefault && !chosen.includes(NO_FOLD) && !chosen.some((f) => drawnFolds.has(f))
})
onMounted(() => drawnFolds.add(props.id))
onBeforeUnmount(() => drawnFolds.delete(props.id))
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
  <section
    v-show="!hidden" ref="el" class="scroll-mt-3 overflow-hidden rounded-[14px] border transition-colors duration-150"
    :class="open ? 'border-input bg-popover' : 'border-border bg-card'"
    data-testid="panel-section" :data-section="id" :data-collapsed="!open">
    <div class="flex items-center gap-1 pr-2">
      <h3 class="flex min-w-0 flex-1">
        <button
          type="button" class="group flex min-h-[62px] min-w-0 flex-1 items-center gap-3 rounded-[13px] py-3 pl-3.5 text-left focus-visible:bg-secondary/60 focus-visible:outline-none"
          :aria-expanded="open" data-testid="panel-section-toggle" @click="toggleFold(id, open)">
          <span
            v-if="icon" class="size-8 shrink-0 place-items-center rounded-[9px] transition-colors duration-150"
            :class="[open ? 'fold-icon-open' : 'bg-secondary text-muted-foreground group-hover:text-foreground', open && $slots.actions ? 'hidden @[400px]/panel:grid' : 'grid']" aria-hidden="true">
            <component :is="icon" :size="16" :stroke-width="1.8" />
          </span>
          <span class="flex min-w-[6rem] flex-1 flex-col gap-0.5">
            <span class="flex min-w-0 items-center gap-1.5 text-sm font-semibold">
              <span class="truncate">{{ title }}</span>
              <span v-if="count" class="shrink-0 font-normal text-muted-foreground tabular-nums">{{ count }}</span>
            </span>
            <span
              v-if="summary && !open" class="truncate text-xs leading-4" :class="warn ? 'text-warning' : 'text-muted-foreground'"
              :title="summary" data-testid="fold-summary">{{ summary }}</span>
          </span>
          <ChevronDown v-if="!(open && $slots.actions)" :size="16" class="mr-1.5 shrink-0 text-faint-foreground transition-[rotate] duration-150 group-hover:text-muted-foreground" :class="open && 'rotate-180'" />
        </button>
      </h3>
      <span v-if="open && $slots.actions" class="flex min-w-0 shrink items-center gap-1 text-[13px] text-muted-foreground [&>*]:min-w-0 [&>*]:truncate">
        <slot name="actions" />
        <button type="button" class="grid size-7 shrink-0 place-items-center rounded-md text-faint-foreground hover:bg-accent hover:text-foreground" :aria-label="`Fold ${title}`" @click="toggleFold(id, open)"><ChevronDown :size="16" class="rotate-180" /></button>
      </span>
    </div>
    <!-- A settings list in a fold is plain rows on the card's edge, never a box inside the card. -->
    <div v-if="open" class="px-1.5 pt-1 pb-4 [&_.settings-empty]:border-0 [&_.settings-empty]:px-2 [&_.settings-list]:rounded-none [&_.settings-list]:border-0 [&_.settings-list>*]:px-2" data-testid="fold-body">
      <slot />
    </div>
  </section>
</template>

<style scoped>
/* The open card's icon in the bot's colour; ink where there is no bot (a group, a project's lists). */
.fold-icon-open {
  color: var(--fold-tint, var(--foreground));
  background: color-mix(in srgb, var(--fold-tint, var(--foreground)) 14%, transparent);
}
</style>
