<script setup lang="ts">
// A sheet over the chat for long editing (instructions, memory, a routine), opened with the
// helpers in `lib/sheet.ts`. Esc, the X or a click outside closes it.
import { BotFace, UiButton } from '@bosun/ui'
import { ExternalLink, X } from 'lucide-vue-next'
import { DialogContent, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui'
import { computed, watchEffect } from 'vue'
import { closeSheet, sheet } from '../../lib/sheet'

const spec = computed(() => sheet.spec)
const bound = computed(() => spec.value?.props() ?? null)
// The bot it was about is gone: nothing to edit.
watchEffect(() => spec.value && !bound.value && closeSheet())
const open = computed({ get: () => !!spec.value && !!bound.value, set: (o) => !o && closeSheet() })
</script>

<template>
  <DialogRoot v-model:open="open">
    <DialogPortal>
      <DialogOverlay class="no-drag fixed inset-0 z-40 bg-black/55" />
      <DialogContent
        v-if="spec && bound" :aria-describedby="undefined" data-testid="settings-sheet" :data-sheet="spec.title"
        class="no-drag fixed top-[6vh] left-1/2 z-50 flex max-h-[88vh] w-[calc(100vw-48px)] -translate-x-1/2 flex-col overflow-hidden rounded-2xl border border-border bg-dialog outline-none"
        :class="spec.width === 'form' ? 'max-w-[640px]' : 'max-w-[880px]'">
        <header class="flex h-14 shrink-0 items-center gap-3 border-b border-border pr-3 pl-5">
          <BotFace v-if="spec.colour" state="idle" still :color="spec.colour" :size="24" />
          <div class="min-w-0 flex-1">
            <DialogTitle class="truncate font-medium">{{ spec.title }}</DialogTitle>
            <p v-if="spec.subtitle" class="truncate text-xs text-muted-foreground">{{ spec.subtitle }}</p>
          </div>
          <UiButton v-if="spec.library" size="sm" variant="ghost" data-testid="sheet-open-library" @click="spec.library()"><ExternalLink :size="13" />Open in Library</UiButton>
          <button type="button" class="grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Close" data-testid="sheet-close" @click="closeSheet">
            <X :size="16" :stroke-width="1.75" />
          </button>
        </header>
        <div class="scroll @container min-h-0 flex-1 px-6 pt-5 pb-6">
          <component :is="spec.component" v-bind="bound" v-on="spec.on ?? {}" />
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
