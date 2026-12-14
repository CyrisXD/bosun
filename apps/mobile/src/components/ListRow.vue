<script setup lang="ts">
// One row of a list: a face or icon, two lines of text, something small on the right.
// `unread`: replies the owner has not read; the name is heavier and a cyan dot sits on the right.
defineProps<{ title: string; line?: string; side?: string; tone?: 'warn' | 'plain'; unread?: boolean }>()
</script>

<template>
  <button type="button" :data-unread="!!unread" class="press flex min-h-[60px] w-full items-center gap-3 px-4 py-2 text-left">
    <slot name="lead" />
    <span class="min-w-0 flex-1">
      <span class="block truncate text-[16px] leading-[21px]" :class="unread ? 'font-semibold' : 'font-medium'">{{ title }}</span>
      <span v-if="line" class="block truncate text-[14px] leading-[19px]" :class="tone === 'warn' ? 'text-warning' : unread ? 'text-foreground' : 'text-muted-foreground'">{{ line }}</span>
    </span>
    <span v-if="side || unread" class="flex shrink-0 flex-col items-end gap-1.5 self-start pt-0.5">
      <span v-if="side" class="text-[13px]" :class="unread ? 'text-foreground' : 'text-faint-foreground'">{{ side }}</span>
      <i v-if="unread" class="size-2.5 rounded-full bg-unread" data-testid="unread-dot" />
    </span>
    <slot />
  </button>
</template>
