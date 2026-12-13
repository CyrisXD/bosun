<script setup lang="ts">
// A list or page with nothing in it yet: one line on what goes here, and the way to add it.
defineProps<{ text: string }>()
</script>

<template>
  <div class="flex min-h-[52px] flex-wrap items-center gap-x-4 gap-y-2 rounded-xl border border-dashed border-input px-4 py-2.5">
    <p class="min-w-0 flex-1 basis-[200px] text-[13px] leading-[18px] text-muted-foreground">{{ text }}</p>
    <div v-if="$slots.default" class="flex shrink-0 flex-wrap items-center gap-1.5"><slot /></div>
  </div>
</template>
