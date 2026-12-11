<script setup lang="ts">
// An automation bot's computer: whether it runs, what its browser shows, and a way to step in.
import { UiButton } from '@bosun/ui'
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; botId: string }>()
const computer = computed(() => props.host.computers.find((c) => c.bot_id === props.botId) ?? null)
const running = computed(() => computer.value?.status === 'running')
const view = ref('')
const busy = ref(false)
const error = ref('')
const typed = ref('')
let timer: ReturnType<typeof setInterval> | undefined

async function refresh(): Promise<void> {
  if (!running.value) return
  try {
    view.value = await props.host.client.call('computer.view', { bot_id: props.botId })
  } catch {
    // The browser may still be starting; the next tick tries again.
  }
}
watch(
  [running, () => props.botId],
  () => {
    clearInterval(timer)
    view.value = ''
    error.value = ''
    if (!running.value) return
    void refresh()
    timer = setInterval(refresh, 2000)
  },
  { immediate: true },
)
onBeforeUnmount(() => clearInterval(timer))

async function toggle(): Promise<void> {
  busy.value = true
  error.value = ''
  try {
    await props.host.client.call(running.value ? 'computer.stop' : 'computer.start', { bot_id: props.botId })
    props.host.computers = await props.host.client.call('computer.list')
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = false
}

// Take control: a click on the picture is a click in the page, at the same spot.
async function click(e: MouseEvent): Promise<void> {
  const img = e.currentTarget as HTMLImageElement
  const x = (e.offsetX * img.naturalWidth) / img.clientWidth
  const y = (e.offsetY * img.naturalHeight) / img.clientHeight
  await props.host.client.call('computer.input', { bot_id: props.botId, x, y }).catch(() => {})
  setTimeout(refresh, 300)
}
async function type(): Promise<void> {
  const text = typed.value
  if (!text) return
  typed.value = ''
  await props.host.client.call('computer.input', { bot_id: props.botId, text }).catch(() => {})
  setTimeout(refresh, 300)
}
</script>

<template>
  <section class="px-3 pb-4" data-testid="computer" :data-status="computer?.status ?? 'none'">
    <div class="flex h-7 items-center px-2">
      <h2 class="text-xs text-faint-foreground">Computer</h2>
      <span class="ml-2 flex items-center gap-1.5 text-xs text-muted-foreground" data-testid="computer-status">
        <i v-if="running" class="size-1.5 rounded-full bg-success" />{{ running ? 'Running' : computer ? 'Stopped' : 'Not started yet' }}
      </span>
      <UiButton class="ml-auto" size="sm" :disabled="busy" data-testid="computer-toggle" @click="toggle">{{ running ? 'Stop' : 'Start' }}</UiButton>
    </div>
    <template v-if="running">
      <img
        v-if="view" :src="`data:image/png;base64,${view}`" alt="The bot's browser" data-testid="computer-view"
        class="mx-2 mt-1 w-[calc(100%-16px)] cursor-pointer rounded-lg border border-border" title="Click to click in the page" @click="click" />
      <p v-else class="px-2 pt-1 text-[13px] text-muted-foreground">Starting the browser.</p>
      <input
        v-model="typed" placeholder="Type into the page, then Return" aria-label="Type into the page" data-testid="computer-type"
        class="selectable mx-2 mt-2 h-8 w-[calc(100%-16px)] rounded-lg border border-input bg-transparent px-2.5 text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring"
        @keydown.enter.prevent="type" />
    </template>
    <p v-else-if="!computer" class="px-2 text-[13px] leading-[18px] text-muted-foreground">Starts when the bot needs a browser or a shell. Stops when idle; its files stay.</p>
    <p v-if="error" class="px-2 pt-1 text-[13px] text-destructive">{{ error }}</p>
  </section>
</template>
