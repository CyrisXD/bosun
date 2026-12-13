<script setup lang="ts">
// A fold: a quiet line that opens to show more. "Learn more" under a one-line hint, or a heading
// with a summary on its right (the accordion of a settings list).
import { ChevronRight } from 'lucide-vue-next'
import { ref } from 'vue'

const props = defineProps<{ label?: string; summary?: string; open?: boolean; testid?: string }>()
const shown = ref(props.open ?? false)
</script>

<template>
  <div :data-testid="testid" :data-open="shown">
    <button
      type="button" class="group flex min-h-7 w-full items-center gap-1.5 text-left text-[13px] text-muted-foreground hover:text-foreground" :aria-expanded="shown"
      @click="shown = !shown">
      <ChevronRight :size="13" :stroke-width="2" class="shrink-0 transition-transform duration-150 motion-reduce:transition-none" :class="shown && 'rotate-90'" />
      <span class="min-w-0 flex-1 truncate">{{ label ?? 'Learn more' }}</span>
      <span v-if="summary && !shown" class="shrink-0 truncate text-faint-foreground">{{ summary }}</span>
    </button>
    <div v-if="shown" class="pt-1.5 pl-[19px] text-[13px] leading-[18px] text-muted-foreground"><slot /></div>
  </div>
</template>
