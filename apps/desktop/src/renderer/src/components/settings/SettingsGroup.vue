<script setup lang="ts">
// One group of a settings page: a title, a line on what it is for, then its rows. Every settings
// page, the panel's and the app's, is built from these, so headings and gaps match everywhere.
defineProps<{ title?: string; hint?: string }>()
</script>

<template>
  <section class="not-first-of-type:mt-8">
    <header v-if="title || hint || $slots.hint || $slots.action" class="flex items-end gap-3 pb-3">
      <div class="min-w-0 flex-1">
        <h3 v-if="title" class="font-medium">{{ title }}</h3>
        <p v-if="hint || $slots.hint" class="text-[13px] leading-[18px] text-muted-foreground" :class="title && 'mt-0.5'"><slot name="hint">{{ hint }}</slot></p>
      </div>
      <slot name="action" />
    </header>
    <slot />
  </section>
</template>
