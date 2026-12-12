<script setup lang="ts">
// One section of the right panel, on every tab: a line above it, its title, then its rows. Click
// the title to fold it; that is remembered per kind of view. `actions` sits at the title's right.
import { ChevronRight } from 'lucide-vue-next'
import { computed, inject } from 'vue'
import { app, toggleCollapsed } from '../../store'

const props = defineProps<{ id: string; title: string; count?: number }>()
const kind = inject<() => string>('panelKind', () => 'panel')
const key = computed(() => `${kind()}:${props.id}`)
const folded = computed(() => app.collapsed.includes(key.value))
</script>

<template>
  <section class="border-t border-border px-3 pt-2 first:border-t-0" :class="folded ? 'pb-2' : 'pb-4'" data-testid="panel-section" :data-section="id" :data-collapsed="folded">
    <div class="flex h-8 items-center gap-1 pr-1">
      <h3 class="flex min-w-0">
      <button type="button" class="group flex h-7 min-w-0 items-center gap-1.5 rounded-md px-2 text-left text-[13px] font-medium" :aria-expanded="!folded" data-testid="panel-section-toggle" @click="toggleCollapsed(key)">
        <span class="truncate">{{ title }}</span>
        <span v-if="count" class="font-normal text-muted-foreground tabular-nums">{{ count }}</span>
        <ChevronRight :size="12" class="shrink-0 text-muted-foreground transition-[opacity,rotate] duration-150 group-hover:opacity-100 group-focus-visible:opacity-100" :class="folded ? 'opacity-100' : 'rotate-90 opacity-0'" />
      </button>
      </h3>
      <span v-if="$slots.actions" class="ml-auto flex shrink-0 items-center gap-1 text-[13px] text-muted-foreground"><slot name="actions" /></span>
    </div>
    <div v-if="!folded">
      <slot />
    </div>
  </section>
</template>
