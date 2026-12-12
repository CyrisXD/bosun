<script setup lang="ts">
// An automation bot's computer: whether it runs, its live screen, and a way to step in.
import { UiButton } from '@bosun/ui'
import { Maximize2 } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { type HostConn, app } from '../store'
import ScreenView from './ScreenView.vue'
import SleepingScreen from './SleepingScreen.vue'

const props = defineProps<{ host: HostConn; botId: string }>()
const computer = computed(() => props.host.computers.find((c) => c.bot_id === props.botId) ?? null)
const status = computed(() => computer.value?.status ?? 'none')
const running = computed(() => status.value === 'running')
const hasSeat = computed(() => status.value !== 'none')
const busy = ref(false)
const error = ref('')
const controlling = ref(false)
// The large view takes over the screen while it shows this bot.
const large = computed(() => app.computers?.focus?.host === props.host.key && app.computers.focus.botId === props.botId)
const STATUS: Record<string, string> = { running: 'Running', stopped: 'Sleeping', missing: 'Sleeping', none: 'Not started yet' }

const confirmRemove = ref(false)
watch([() => props.botId, running], () => {
  controlling.value = false
  confirmRemove.value = false
  error.value = ''
})
// Control belongs to the view that asked for it: opening the large view gives it back.
watch(large, (on) => on && (controlling.value = false))

async function remove(): Promise<void> {
  if (!confirmRemove.value) {
    confirmRemove.value = true
    return
  }
  confirmRemove.value = false
  await call('computer.destroy')
}

async function call(method: 'computer.start' | 'computer.stop' | 'computer.release' | 'computer.destroy'): Promise<void> {
  busy.value = true
  error.value = ''
  try {
    await props.host.client.call(method, { bot_id: props.botId })
    props.host.computers = await props.host.client.call('computer.list')
  } catch (e) {
    error.value = (e as Error).message
  }
  busy.value = false
}

async function release(): Promise<void> {
  controlling.value = false
  await call('computer.release')
}

async function setMode(mode: 'private' | 'team'): Promise<void> {
  error.value = ''
  try {
    await props.host.client.call('computer.set_mode', { bot_id: props.botId, mode })
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <section class="border-t border-border px-3 pt-2 pb-4 first:border-t-0" data-testid="computer" :data-status="status" :data-mode="computer?.mode">
    <div class="flex h-8 items-center px-2">
      <h3 class="text-[13px] font-medium">Computer</h3>
      <span class="ml-2 flex items-center gap-1.5 text-[13px] text-muted-foreground" data-testid="computer-status">
        <i v-if="running" class="size-1.5 rounded-full bg-success" />{{ STATUS[status] ?? status }}<template v-if="hasSeat && computer?.mode === 'team'"> · Team</template>
      </span>
      <button v-if="running" type="button" class="ml-auto grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Open the screen large" data-testid="computer-large" @click="app.computers = { focus: { host: host.key, botId } }">
        <Maximize2 :size="14" :stroke-width="1.75" />
      </button>
      <UiButton :class="running ? 'ml-1' : 'ml-auto'" size="sm" :disabled="busy" data-testid="computer-toggle" @click="call(running ? 'computer.stop' : 'computer.start')">{{ running ? 'Stop' : 'Start' }}</UiButton>
    </div>
    <template v-if="running">
      <div class="mx-2 mt-1">
        <ScreenView v-if="!large" :host="host" :bot-id="botId" :control="controlling" @ended="controlling = false" @refused="(m) => ((error = m), (controlling = false))" />
        <p v-else class="text-[13px] text-muted-foreground">Open in the large view.</p>
      </div>
      <div v-if="!large" class="mx-2 mt-2 flex items-center gap-2">
        <UiButton v-if="!controlling" size="sm" data-testid="computer-control" @click="((error = ''), (controlling = true))">Take control</UiButton>
        <UiButton v-else size="sm" variant="primary" data-testid="computer-release" @click="release">Release</UiButton>
        <span class="text-[13px] leading-[18px] text-muted-foreground">{{ controlling ? 'Your mouse and keyboard drive this screen. The bot waits.' : 'Live. You are only watching.' }}</span>
      </div>
    </template>
    <template v-else-if="!hasSeat">
      <p class="px-2 text-[13px] leading-[18px] text-muted-foreground">A Linux desktop with a browser. It starts when the bot needs it and sleeps when idle; its files stay.</p>
      <div class="mx-2 mt-2 flex items-center gap-2 text-[13px] text-muted-foreground">
        <div class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Kind of computer">
          <button
            v-for="m in ['private', 'team'] as const" :key="m" type="button" role="radio" :aria-checked="(computer?.mode ?? 'private') === m" :data-computer-mode="m"
            class="h-7 rounded-md px-3 capitalize" :class="(computer?.mode ?? 'private') === m ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="setMode(m)">
            {{ m }}
          </button>
        </div>
        <span class="leading-[18px]">{{ (computer?.mode ?? 'private') === 'team' ? 'Shares a shell and its files with your other team bots. Its screen and browser stay its own.' : 'Its own computer. No other bot can reach it.' }}</span>
      </div>
    </template>
    <template v-else>
      <div class="mx-2 mt-1">
        <SleepingScreen :busy="busy" @wake="call('computer.start')" />
      </div>
      <p class="px-2 pt-2 text-[13px] leading-[18px] text-muted-foreground">It wakes when the bot needs it, or click the screen to look at it.</p>
      <button type="button" class="mx-2 mt-1 text-[13px] text-muted-foreground hover:text-foreground" :class="confirmRemove && 'text-destructive hover:text-destructive'" :disabled="busy" data-testid="computer-remove" @click="remove">
        {{ confirmRemove ? 'Remove its files and browser logins for good' : 'Remove this computer' }}
      </button>
    </template>
    <p v-if="error" class="px-2 pt-1 text-[13px] text-destructive" data-testid="computer-error">{{ error }}</p>
  </section>
</template>
