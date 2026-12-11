<script setup lang="ts">
// One section of the right panel. Click its title to fold it; that is remembered per kind of view.
import { ChevronRight } from 'lucide-vue-next'
import { computed, inject } from 'vue'
import { app, toggleCollapsed } from '../../store'

const props = defineProps<{ id: string; title: string; count?: number }>()
const kind = inject<() => string>('panelKind', () => 'panel')
const key = computed(() => `${kind()}:${props.id}`)
const folded = computed(() => app.collapsed.includes(key.value))
</script>

<template>
  <section class="px-3 pb-3" data-testid="panel-section" :data-section="id" :data-collapsed="folded">
    <button type="button" class="group flex h-7 w-full items-center gap-1 rounded-md px-2 text-left text-xs text-faint-foreground hover:text-muted-foreground" :aria-expanded="!folded" data-testid="panel-section-toggle" @click="toggleCollapsed(key)">
      <span>{{ title }}</span>
      <span v-if="count" class="tabular-nums">{{ count }}</span>
      <ChevronRight :size="12" class="ml-auto opacity-0 transition-transform group-hover:opacity-100 group-focus-visible:opacity-100" :class="!folded && 'rotate-90'" />
    </button>
    <div v-if="!folded">
      <slot />
    </div>
  </section>
</template>
