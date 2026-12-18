<script setup lang="ts">
// The Computer mode of an automation bot: its computer live, as large as the panel allows, with
// Take control / Give back, start and stop and its state in the panel's top row. What kind of
// computer it is and removing it sit at the foot.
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
const kind = computed(() => (computer.value?.mode ?? 'private') as 'private' | 'team')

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
    props.host.computers = await props.host.client.call('computer.list')
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <Teleport defer to="#panel-head">
    <div class="no-drag flex min-w-0 flex-1 items-center gap-1.5">
      <span class="flex min-w-0 items-center gap-1.5 truncate px-1 text-[13px]" data-testid="computer-status">
        <i v-if="running" class="size-1.5 shrink-0 rounded-full bg-success" />{{ STATUS[status] ?? status }}<template v-if="hasSeat && kind === 'team'"> · Team</template>
      </span>
      <span class="ml-auto" />
      <template v-if="running && !large">
        <UiButton v-if="!controlling" size="xs" data-testid="computer-control" @click="((error = ''), (controlling = true))">Take control</UiButton>
        <UiButton v-else size="xs" variant="primary" data-testid="computer-release" @click="release">Give back</UiButton>
      </template>
      <button v-if="running" type="button" class="grid size-7 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Open the screen large" title="Open the screen large" data-testid="computer-large" @click="app.computers = { focus: { host: host.key, botId } }">
        <Maximize2 :size="13" :stroke-width="1.75" />
      </button>
      <UiButton size="xs" variant="ghost" :disabled="busy" data-testid="computer-toggle" @click="call(running ? 'computer.stop' : 'computer.start')">{{ running ? 'Stop' : 'Start' }}</UiButton>
    </div>
  </Teleport>

  <section class="scroll flex min-h-0 flex-1 flex-col" data-testid="computer" :data-status="status" :data-mode="computer?.mode">
    <div class="px-3 pt-1">
      <template v-if="running">
        <ScreenView v-if="!large" :host="host" :bot-id="botId" :control="controlling" @ended="controlling = false" @refused="(m) => ((error = m), (controlling = false))" />
        <p v-else class="px-2 py-6 text-center text-[13px] text-muted-foreground">Open in the large view.</p>
        <p v-if="!large" class="px-2 pt-2 text-[13px] leading-[18px] text-muted-foreground" data-testid="computer-hint">{{ controlling ? 'Your mouse and keyboard drive this screen. The agent waits.' : 'Live. You are only watching.' }}</p>
      </template>
      <template v-else-if="hasSeat">
        <SleepingScreen :busy="busy" @wake="call('computer.start')" />
        <p class="px-2 pt-2 text-[13px] leading-[18px] text-muted-foreground">It wakes when the agent needs it, or click the screen to look at it.</p>
      </template>
      <template v-else>
        <SleepingScreen fresh :busy="busy" @wake="call('computer.start')" />
        <p class="px-2 pt-2 text-[13px] leading-[18px] text-muted-foreground">A Linux desktop with a browser. It starts when the agent needs it and sleeps when idle; its files stay.</p>
      </template>
      <p v-if="error" class="selectable px-2 pt-2 text-[13px] text-destructive" data-testid="computer-error">{{ error }}</p>
    </div>

    <!-- Its settings, at the foot. -->
    <div class="mt-auto border-t border-border px-5 pt-3 pb-5" data-testid="computer-settings">
      <h3 class="pb-2 text-[13px] font-medium">This computer</h3>
      <div class="flex flex-wrap items-center gap-x-3 gap-y-2 text-[13px] text-muted-foreground">
        <span v-if="hasSeat" class="text-foreground capitalize">{{ kind }}</span>
        <div v-else class="flex rounded-lg bg-secondary p-0.5" role="radiogroup" aria-label="Kind of computer">
          <button
            v-for="m in ['private', 'team'] as const" :key="m" type="button" role="radio" :aria-checked="kind === m" :data-computer-mode="m"
            class="h-7 rounded-md px-3 capitalize" :class="kind === m ? 'bg-popover text-foreground' : 'text-muted-foreground'" @click="setMode(m)">
            {{ m }}
          </button>
        </div>
        <span class="min-w-0 flex-1 basis-[180px] leading-[18px]">{{ kind === 'team' ? 'Shares a shell and its files with your other team agents. Its screen and browser stay its own.' : 'Its own computer. No other agent can reach it.' }}</span>
      </div>
      <button
        v-if="hasSeat && !running" type="button" class="mt-3 text-[13px] text-muted-foreground hover:text-foreground" :class="confirmRemove && 'text-destructive hover:text-destructive'" :disabled="busy"
        data-testid="computer-remove" @click="remove" @blur="confirmRemove = false">
        {{ confirmRemove ? 'Remove its files and browser logins for good' : 'Remove this computer' }}
      </button>
    </div>
  </section>
</template>
