<script setup lang="ts">
// Live worker terminals. Terminals are off screen by default; this drawer opens from the chat.
import { X } from 'lucide-vue-next'
import { app } from '../store'
</script>

<template>
  <section class="h-[280px] shrink-0 border-t border-border bg-card" data-testid="terminal-drawer" aria-label="Terminals">
    <div class="flex h-9 items-center px-4 text-[13px] text-muted-foreground">
      <span>Terminals</span>
      <button type="button" class="ml-auto grid size-7 place-items-center rounded-lg hover:bg-accent" aria-label="Close terminals" @click="app.drawerOpen = false"><X :size="14" /></button>
    </div>
    <p class="px-4 pt-8 text-center text-[13px] text-muted-foreground">No workers running.</p>
  </section>
</template>
