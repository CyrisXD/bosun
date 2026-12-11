<script setup lang="ts">
// A new bot needs a name and a face. Its job is told in chat.
import type { BotKind } from '@bosun/client'
import { BOT_COLORS, BotFace, UiButton } from '@bosun/ui'
import { ref, watch } from 'vue'
import { app, createBot } from '../store'
import ModalShell from './ModalShell.vue'

const KINDS: { value: BotKind; label: string }[] = [
  { value: 'project', label: 'Project' },
  { value: 'group-member', label: 'Group' },
  { value: 'automation', label: 'Automation' },
]
const name = ref('')
const colour = ref<string>(BOT_COLORS[0].hex)
const kind = ref<BotKind>('project')
const hostKey = ref('local')
const error = ref('')
const input = ref<HTMLInputElement>()

watch(
  () => app.createOpen,
  (open) => {
    if (!open) return
    name.value = ''
    error.value = ''
    hostKey.value = app.sel?.host ?? app.hosts[0]?.key ?? 'local'
    // Start on a colour no bot on this host uses yet.
    const used = new Set(app.hosts.flatMap((h) => h.bots.map((b) => b.colour)))
    colour.value = BOT_COLORS.find((c) => !used.has(c.hex))?.hex ?? BOT_COLORS[0].hex
    setTimeout(() => input.value?.focus(), 30)
  },
)

async function create(): Promise<void> {
  if (!name.value.trim()) return
  try {
    await createBot(hostKey.value, { name: name.value, colour: colour.value, kind: kind.value })
    app.createOpen = false
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <ModalShell v-model:open="app.createOpen" title="New bot" width="380px">
    <form class="flex flex-col items-center gap-5 p-6" data-testid="create-bot" @submit.prevent="create">
      <BotFace :state="name.trim() ? 'listening' : 'idle'" :color="colour" :size="96" />
      <input
        ref="input" v-model="name" placeholder="Name" aria-label="Bot name" data-testid="bot-name"
        class="selectable h-9 w-full rounded-lg border border-input bg-transparent px-3 text-center text-[15px] outline-none focus:border-ring" />
      <div class="flex gap-2" role="radiogroup" aria-label="Colour">
        <button
          v-for="c in BOT_COLORS" :key="c.hex" type="button" role="radio" :aria-checked="colour === c.hex" :aria-label="c.name"
          class="grid size-7 place-items-center rounded-full border" :class="colour === c.hex ? 'border-foreground' : 'border-transparent'" @click="colour = c.hex">
          <i class="size-4 rounded-full" :style="{ background: c.hex }" />
        </button>
      </div>
      <div class="flex w-full rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Kind">
        <button
          v-for="k in KINDS" :key="k.value" type="button" role="radio" :aria-checked="kind === k.value" :data-kind="k.value"
          class="h-7 flex-1 rounded-md text-[13px]" :class="kind === k.value ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="kind = k.value">
          {{ k.label }}
        </button>
      </div>
      <select v-if="app.hosts.length > 1" v-model="hostKey" aria-label="Host" data-testid="bot-host" class="h-8 w-full rounded-lg border border-input bg-transparent px-2 outline-none">
        <option v-for="h in app.hosts" :key="h.key" :value="h.key">On {{ h.info?.name ?? h.key }}</option>
      </select>
      <p v-if="error" class="text-[13px] text-destructive">{{ error }}</p>
      <UiButton variant="primary" size="lg" block type="submit" data-testid="create-bot-submit" :disabled="!name.trim()">Create</UiButton>
      <button
        v-if="app.hosts.some((h) => h.bots.length > 1)" type="button" data-testid="open-new-group"
        class="-mt-2 text-[13px] text-muted-foreground hover:text-foreground" @click="((app.createOpen = false), (app.groupOpen = true))">
        Put bots in a group instead
      </button>
    </form>
  </ModalShell>
</template>
