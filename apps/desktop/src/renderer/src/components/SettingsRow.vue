<script setup lang="ts">
// One row of a settings list: a label (with an optional hint under it) and its control.
// Where the list is narrow (a slim right panel) a control that does not fit drops under its label.
defineProps<{ label: string; hint?: string; stacked?: boolean }>()
</script>

<template>
  <div class="px-4" :class="stacked ? 'flex flex-col gap-2 py-3' : 'flex flex-wrap items-center gap-x-4 gap-y-2 py-3 @[500px]:min-h-[52px] @[500px]:flex-nowrap @[500px]:py-2'">
    <div class="min-w-0" :class="!stacked && 'flex-1 basis-[150px]'">
      <div>{{ label }}</div>
      <div v-if="hint" class="text-[13px] leading-[18px] text-muted-foreground">{{ hint }}</div>
    </div>
    <div class="min-w-0" :class="!stacked && 'flex max-w-full @[500px]:ml-auto @[500px]:min-w-fit @[500px]:shrink-0 @[500px]:basis-[280px] @[500px]:justify-end'">
      <slot />
    </div>
  </div>
</template>
