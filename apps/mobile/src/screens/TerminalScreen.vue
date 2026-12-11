<script setup lang="ts">
// A worker's terminal as text, read again every two seconds while it is on screen. Read only.
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import TopBar from '../components/TopBar.vue'
import { RUNNING, type Screen, hostOf } from '../store'

const props = defineProps<{ screen: Extract<Screen, { name: 'terminal' }> }>()
const host = computed(() => hostOf(props.screen.host))
const worker = computed(() => host.value?.workers.find((w) => w.id === props.screen.workerId) ?? null)
const text = ref<string | null>(null)
const error = ref('')
const box = ref<HTMLElement>()
let timer = 0

async function read(): Promise<void> {
  if (!host.value || document.visibilityState !== 'visible') return
  try {
    const el = box.value
    const pinned = !el || el.scrollHeight - el.scrollTop - el.clientHeight < 40
    text.value = await host.value.client.call('worker.read', { id: props.screen.workerId, lines: 200 })
    error.value = ''
    if (pinned) {
      await nextTick()
      if (box.value) box.value.scrollTop = box.value.scrollHeight
    }
  } catch (e) {
    error.value = (e as Error).message
  }
}
onMounted(() => {
  void read()
  timer = window.setInterval(() => void read(), 2000)
})
onBeforeUnmount(() => window.clearInterval(timer))
</script>

<template>
  <div class="flex h-full flex-col bg-background" data-testid="terminal">
    <TopBar :title="worker?.name ?? 'Terminal'" :subtitle="worker ? (RUNNING.includes(worker.status) ? 'Running · updates every 2 s' : `Ended · ${worker.status}`) : ''" />
    <div ref="box" class="scroll min-h-0 flex-1 overflow-auto px-3 py-2">
      <p v-if="error" class="pt-6 text-[15px] text-destructive">{{ error }}</p>
      <p v-else-if="text === null" class="pt-10 text-center text-muted-foreground">Reading the terminal…</p>
      <p v-else-if="!text.trim()" class="pt-10 text-center text-muted-foreground">Nothing printed yet.</p>
      <pre v-else class="selectable w-max min-w-full font-mono text-[12px] leading-[17px]" data-testid="terminal-text">{{ text }}</pre>
    </div>
  </div>
</template>
