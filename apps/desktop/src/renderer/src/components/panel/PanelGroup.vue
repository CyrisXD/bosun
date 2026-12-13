<script setup lang="ts">
// A group of the panel's folds under a small heading ("Setup", "Running"). With no title it is a
// gap only (Danger at the foot). While ⌘F filters the folds the headings step aside.
import { app } from '../../store'

defineProps<{ id: string; title?: string }>()
</script>

<template>
  <section class="flex flex-col gap-2" data-testid="panel-group" :data-group="id">
    <h2
      v-if="title && !app.panelFilter?.trim()" class="pl-1 text-[11px] leading-4 font-semibold tracking-[0.08em] text-faint-foreground uppercase"
      data-testid="panel-group-title">{{ title }}</h2>
    <slot />
  </section>
</template>
