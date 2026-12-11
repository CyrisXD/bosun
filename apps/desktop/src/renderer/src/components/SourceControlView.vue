<script setup lang="ts">
// A project's Source control tab.
import { selectedProject } from '../store'
import ViewHeader from './ViewHeader.vue'
</script>

<template>
  <section v-if="selectedProject" class="flex min-w-0 flex-1 flex-col" data-testid="source-control">
    <ViewHeader />
    <div class="grid min-h-0 flex-1 place-items-center">
      <p class="text-muted-foreground" data-testid="source-empty">Nothing to show here yet.</p>
    </div>
  </section>
</template>
