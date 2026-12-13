<script setup lang="ts">
// One group of a settings page: a title, one muted line on what it is for, then its rows. Every
// settings page, the panel's and the app's, is built from these, so headings and gaps match
// everywhere. A longer explanation goes behind "Learn more" (the `more` slot).
import { settingKey } from '../../lib/settingsIndex'
import Disclosure from './Disclosure.vue'

defineProps<{ title?: string; hint?: string }>()
</script>

<template>
  <section class="not-first-of-type:mt-8" :data-setting="title ? settingKey(title) : undefined">
    <header v-if="title || hint || $slots.hint || $slots.action || $slots.more" class="flex items-end gap-3 pb-3">
      <div class="min-w-0 flex-1">
        <h3 v-if="title" class="font-medium">{{ title }}</h3>
        <p v-if="hint || $slots.hint" class="text-[13px] leading-[18px] text-muted-foreground" :class="title && 'mt-0.5'"><slot name="hint">{{ hint }}</slot></p>
        <Disclosure v-if="$slots.more" class="mt-0.5"><slot name="more" /></Disclosure>
      </div>
      <slot name="action" />
    </header>
    <slot />
  </section>
</template>
