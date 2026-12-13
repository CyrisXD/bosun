<script setup lang="ts">
// Back to the list, when an item or the Add form covers it (a page under 880 px).
import { ArrowLeft } from 'lucide-vue-next'

defineEmits<{ back: [] }>()
</script>

<template>
  <button
    type="button" class="-ml-2 mb-2 flex h-8 items-center gap-2 rounded-lg px-2 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground" data-testid="library-back"
    @click="$emit('back')">
    <ArrowLeft :size="14" :stroke-width="1.75" />Back
  </button>
</template>
