<script setup lang="ts">
// One row of a list: a face or icon, two lines of text, something small on the right.
defineProps<{ title: string; line?: string; side?: string; tone?: 'warn' | 'plain' }>()
</script>

<template>
  <button type="button" class="press flex min-h-[60px] w-full items-center gap-3 px-4 py-2 text-left">
    <slot name="lead" />
    <span class="min-w-0 flex-1">
      <span class="block truncate text-[16px] leading-[21px] font-medium">{{ title }}</span>
      <span v-if="line" class="block truncate text-[14px] leading-[19px]" :class="tone === 'warn' ? 'text-warning' : 'text-muted-foreground'">{{ line }}</span>
    </span>
    <span v-if="side" class="shrink-0 self-start pt-0.5 text-[13px] text-faint-foreground">{{ side }}</span>
    <slot />
  </button>
</template>
