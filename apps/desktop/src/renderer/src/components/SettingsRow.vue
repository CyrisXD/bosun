<script setup lang="ts">
// One row of a settings list: a label (with an optional hint under it) and its control.
defineProps<{ label: string; hint?: string; stacked?: boolean }>()
</script>

<template>
  <div class="px-4" :class="stacked ? 'flex flex-col gap-2 py-3' : 'flex min-h-[52px] items-center gap-4 py-2'">
    <div class="min-w-0" :class="!stacked && 'w-[250px] shrink-0'">
      <div>{{ label }}</div>
      <div v-if="hint" class="text-[13px] leading-[18px] text-muted-foreground">{{ hint }}</div>
    </div>
    <div class="min-w-0" :class="!stacked && 'ml-auto flex flex-1 justify-end'">
      <slot />
    </div>
  </div>
</template>
