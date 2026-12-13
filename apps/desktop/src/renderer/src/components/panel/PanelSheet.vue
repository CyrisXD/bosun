<script setup lang="ts">
// Long edits that do not fit a panel: a sheet over the chat, at a width that is comfortable to
// write in (the bot's instructions, its memory files). The panel stays where it was beside it.
// Esc or the cross closes it; what was typed is saved as it is with the sections' own rules.
import { X } from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { app, panelWidth, selectedBot, selectedHost, sidebarWidth } from '../../store'
import SectionInstructions from '../settings/SectionInstructions.vue'
import SectionMemory from '../settings/SectionMemory.vue'

const TITLE: Record<string, string> = { instructions: 'Instructions', memory: 'Memory' }
const box = ref<HTMLElement>()
const right = computed(() => (app.panelOpen ? panelWidth.value : 0))
function key(e: KeyboardEvent): void {
  if (e.key === 'Escape' && app.sheet) {
    e.stopPropagation()
    app.sheet = ''
  }
}
onMounted(() => window.addEventListener('keydown', key, true))
onBeforeUnmount(() => window.removeEventListener('keydown', key, true))
watch(
  () => app.sheet,
  async (open) => {
    if (!open) return
    await nextTick()
    box.value?.querySelector<HTMLElement>('textarea, input')?.focus()
  },
)
</script>

<template>
  <Transition enter-from-class="opacity-0 translate-y-1" leave-to-class="opacity-0" enter-active-class="transition duration-150 ease-out" leave-active-class="transition duration-100">
    <section
      v-if="app.sheet && selectedBot && selectedHost" ref="box" class="fixed inset-y-0 z-20 flex flex-col bg-background" :style="{ left: `${sidebarWidth}px`, right: `${right}px` }"
      role="dialog" :aria-label="`${TITLE[app.sheet]} of ${selectedBot.name}`" data-testid="panel-sheet" :data-sheet="app.sheet">
      <header class="drag flex h-11 shrink-0 items-center gap-2 px-5">
        <h2 class="truncate font-medium">{{ TITLE[app.sheet] }}<span class="font-normal text-muted-foreground"> · {{ selectedBot.name }}</span></h2>
        <button type="button" class="no-drag ml-auto grid size-8 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Close" title="Close (Esc)" data-testid="sheet-close" @click="app.sheet = ''">
          <X :size="16" :stroke-width="1.75" />
        </button>
      </header>
      <div class="scroll min-h-0 flex-1">
        <div class="mx-auto w-full max-w-3xl px-6 pt-2 pb-16">
          <SectionInstructions v-if="app.sheet === 'instructions'" :host="selectedHost" :bot="selectedBot" />
          <SectionMemory v-else :host="selectedHost" :bot="selectedBot" />
        </div>
      </div>
    </section>
  </Transition>
</template>
