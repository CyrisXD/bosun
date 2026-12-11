<script setup lang="ts">
import { DialogContent, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui'

defineProps<{ open: boolean; title: string; width?: string; top?: string; maxHeight?: string }>()
defineEmits<{ 'update:open': [open: boolean] }>()
</script>

<template>
  <DialogRoot :open="open" @update:open="(o) => $emit('update:open', o)">
    <DialogPortal>
      <!-- no-drag: a window drag region under a dialog takes every click, whatever is drawn over it. -->
      <DialogOverlay class="no-drag fixed inset-0 z-40 bg-black/55" />
      <DialogContent
        :aria-describedby="undefined"
        class="no-drag fixed left-1/2 z-50 -translate-x-1/2 overflow-hidden rounded-2xl border border-border bg-dialog outline-none"
        :style="{ width: width ?? '420px', top: top ?? '16%', maxHeight: maxHeight ?? '76vh' }"
      >
        <DialogTitle class="sr-only">{{ title }}</DialogTitle>
        <slot />
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
