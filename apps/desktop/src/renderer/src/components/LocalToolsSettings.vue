<script setup lang="ts">
// Free tools that run on the host itself, installed with one click: Bosun installs the program,
// downloads its model and checks it runs, then gives it to the bots picked here as a skill.
import type { LocalTool, SimStatus } from '@bosun/client'
import { BotFace, UiButton } from '@bosun/ui'
import { ImageIcon, LoaderCircle, Smartphone } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { EMPTY } from '../lib/botEdit'
import { app, onChanged, selectedHost } from '../store'
import SettingsGroup from './settings/SettingsGroup.vue'
import SimSetup from './SimSetup.vue'

const host = computed(() => selectedHost.value ?? app.hosts[0] ?? null)
const tools = ref<LocalTool[]>([])
const error = ref('')
const removing = ref('')
const busy = ref('')

const sims = ref<SimStatus | null>(null)
async function loadSims(): Promise<void> {
  sims.value = (await host.value?.client.call('sim.status').catch(() => null)) ?? sims.value
}
async function load(): Promise<void> {
  if (!host.value) return
  tools.value = await host.value.client.call('localtool.list').catch((e: Error) => {
    error.value = e.message
    return tools.value
  })
}
const stop = onChanged((key, topic) => {
  if (key === host.value?.key && (topic === 'localtools' || topic === 'bots' || topic.startsWith('skills:'))) void load()
  if (key === host.value?.key && topic === 'sims') void loadSims()
})
onMounted(load)
onMounted(loadSims)
onBeforeUnmount(stop)

async function call(method: 'localtool.install' | 'localtool.cancel' | 'localtool.remove', id: string, model?: string): Promise<void> {
  if (!host.value) return
  error.value = ''
  busy.value = id
  try {
    await host.value.client.call(method, model ? { id, model } : { id })
  } catch (e) {
    error.value = (e as Error).message
  } finally {
    busy.value = ''
    removing.value = ''
    await load()
  }
}
async function give(id: string, botId: string, on: boolean): Promise<void> {
  if (!host.value) return
  error.value = ''
  await host.value.client.call('localtool.give', { id, bot_id: botId, on }).catch((e: Error) => (error.value = e.message))
  await load()
}
async function modelCall(method: 'localtool.select' | 'localtool.model.remove', id: string, model: string): Promise<void> {
  if (!host.value) return
  error.value = ''
  removing.value = ''
  await host.value.client.call(method, { id, model }).catch((e: Error) => (error.value = e.message))
  await load()
}
function removeModel(id: string, model: string): void {
  const key = `${id}:${model}`
  if (removing.value !== key) removing.value = key
  else void modelCall('localtool.model.remove', id, model)
}
function remove(id: string): void {
  if (removing.value !== id) removing.value = id
  else void call('localtool.remove', id)
}

const gb = (bytes: number): string => `${(bytes / 1e9).toFixed(bytes < 10e9 ? 1 : 0)} GB`
const percent = (t: LocalTool): number => (t.job && t.job.total_bytes > 0 ? Math.min(100, Math.round((t.job.done_bytes / t.job.total_bytes) * 100)) : 0)
</script>

<template>
  <SettingsGroup v-if="host" :hint="`Free tools that run on ${host.info?.name ?? host.key} itself. Bosun installs them and teaches the bots you pick how to use them. Nothing leaves the machine.`" data-testid="local-tools">
    <p v-if="!tools.length" :class="EMPTY">Looking…</p>
    <div v-for="t in tools" :key="t.id" class="rounded-xl border border-border" data-testid="local-tool" :data-tool="t.id" :data-state="t.job?.state ?? t.state">
      <div class="flex gap-3 px-4 py-3">
        <span class="grid size-9 shrink-0 place-items-center rounded-lg bg-secondary text-muted-foreground"><ImageIcon :size="18" :stroke-width="1.75" /></span>
        <div class="min-w-0 flex-1">
          <div class="font-medium">{{ t.name }}</div>
          <p class="text-[13px] leading-[18px] text-muted-foreground">{{ t.summary }}</p>
          <p class="mt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="local-tool-detail">
            <template v-if="t.state === 'ready'">Installed · {{ t.model }}<template v-if="t.version"> · mflux {{ t.version }}</template></template>
            <template v-else>{{ t.model }} with mflux · downloads about {{ gb(t.download_bytes) }}</template>
          </p>
          <p v-if="t.warning && t.models.length <= 1" class="mt-1 text-[13px] leading-[18px] text-amber-600 dark:text-amber-400">{{ t.warning }}</p>
        </div>
        <div class="flex shrink-0 items-start gap-1.5">
          <template v-if="t.unsupported" />
          <template v-else-if="t.job?.state === 'running'">
            <UiButton size="sm" variant="ghost" data-testid="local-tool-cancel" @click="call('localtool.cancel', t.id)">Cancel</UiButton>
          </template>
          <UiButton v-else-if="t.state !== 'ready'" size="sm" variant="primary" :disabled="busy === t.id" data-testid="local-tool-install" @click="call('localtool.install', t.id)">
            {{ t.job?.state === 'failed' ? 'Try again' : t.state === 'installed' ? 'Finish install' : 'Install' }}
          </UiButton>
        </div>
      </div>

      <p v-if="t.unsupported" class="border-t border-border px-4 py-3 text-[13px] leading-[18px] text-muted-foreground">{{ t.unsupported }}</p>

      <div v-if="t.job?.state === 'running'" class="border-t border-border px-4 py-3" data-testid="local-tool-progress" role="status">
        <div class="flex items-center gap-2 text-[13px] leading-[18px]">
          <LoaderCircle :size="14" class="animate-spin text-muted-foreground motion-reduce:animate-none" />
          <span class="flex-1">{{ t.job.step }}…</span>
          <span v-if="t.job.total_bytes" class="text-muted-foreground tabular-nums">{{ gb(t.job.done_bytes) }} of {{ gb(t.job.total_bytes) }}</span>
        </div>
        <div v-if="t.job.total_bytes" class="mt-2 h-1.5 overflow-hidden rounded-full bg-secondary">
          <div class="h-full rounded-full bg-primary transition-[width] duration-500" :style="{ width: `${percent(t)}%` }" />
        </div>
      </div>
      <div v-else-if="t.job?.state === 'failed'" class="flex items-start gap-2 border-t border-border px-4 py-3 text-[13px] leading-[18px]" data-testid="local-tool-failed">
        <span class="min-w-0 flex-1 text-destructive">Install failed: {{ t.job.error }}</span>
        <UiButton size="xs" variant="ghost" @click="call('localtool.cancel', t.id)">Dismiss</UiButton>
      </div>

      <template v-if="!t.unsupported && t.models.length > 1">
        <div class="border-t border-border px-4 pt-3 pb-1 text-[13px] leading-[18px] text-muted-foreground">Models</div>
        <div class="px-2 pb-2">
          <div v-for="m in t.models" :key="m.id" class="flex items-start gap-3 rounded-lg px-2 py-2" data-testid="local-model" :data-model="m.id" :data-ready="m.ready" :data-selected="m.selected">
            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-2">
                <span>{{ m.name }}</span>
                <span v-if="m.selected" class="rounded-full border border-border px-2 py-0.5 text-[12px] leading-4 text-muted-foreground">In use</span>
              </div>
              <p class="text-[13px] leading-[18px] text-muted-foreground">{{ m.summary }}</p>
              <p class="text-[13px] leading-[18px] text-faint-foreground">{{ m.ready ? 'Downloaded' : `Downloads ${gb(m.download_bytes)}` }} · {{ m.licence }}, free to use</p>
              <p v-if="m.warning" class="text-[13px] leading-[18px] text-amber-600 dark:text-amber-400">{{ m.warning }}</p>
            </div>
            <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
              <template v-if="m.ready">
                <UiButton v-if="!m.selected" size="xs" variant="secondary" data-testid="local-model-use" @click="modelCall('localtool.select', t.id, m.id)">Use</UiButton>
                <template v-if="m.managed">
                  <UiButton v-if="removing === `${t.id}:${m.id}`" size="xs" variant="destructive" data-testid="local-model-delete-confirm" @click="removeModel(t.id, m.id)">Delete {{ gb(m.download_bytes) }}</UiButton>
                  <UiButton v-else size="xs" variant="ghost" data-testid="local-model-delete" @click="removeModel(t.id, m.id)">Delete</UiButton>
                </template>
              </template>
              <span v-else-if="t.job?.state === 'running' && t.job.model === m.id" class="text-[13px] text-muted-foreground">Downloading…</span>
              <UiButton v-else size="xs" variant="secondary" :disabled="t.job?.state === 'running' || busy === t.id" data-testid="local-model-download" @click="call('localtool.install', t.id, m.id)">Download</UiButton>
            </div>
          </div>
        </div>
      </template>

      <template v-if="t.state === 'ready' && !t.job">
        <div class="border-t border-border px-4 pt-3 pb-1 text-[13px] leading-[18px] text-muted-foreground">Bots that can use it</div>
        <div v-if="host.bots.length" class="px-2 pb-2">
          <label v-for="b in host.bots" :key="b.id" class="flex h-10 cursor-pointer items-center gap-2.5 rounded-lg px-2 hover:bg-accent" data-testid="local-tool-bot" :data-bot="b.id">
            <BotFace state="idle" still :color="b.colour" :size="22" />
            <span class="min-w-0 flex-1 truncate">{{ b.name }}</span>
            <input type="checkbox" class="switch" :checked="t.bots.includes(b.id)" :aria-label="`${b.name} can make images`" @change="give(t.id, b.id, ($event.target as HTMLInputElement).checked)" />
          </label>
        </div>
        <p v-else class="px-4 pb-3 text-[13px] text-muted-foreground">No bots yet.</p>
      </template>

      <div v-if="!t.unsupported && !t.job && (t.state !== 'missing' || t.bots.length) && (t.managed || t.bots.length)" class="flex justify-end border-t border-border px-4 py-2">
        <UiButton v-if="removing === t.id" size="xs" variant="destructive" data-testid="local-tool-remove-confirm" @click="remove(t.id)">
          {{ t.managed ? 'Remove, with its model' : 'Take it from every bot' }}
        </UiButton>
        <UiButton v-else size="xs" variant="ghost" data-testid="local-tool-remove" @click="remove(t.id)">{{ t.managed ? 'Remove' : 'Take from bots' }}</UiButton>
      </div>
    </div>
    <div v-for="p in sims ? [sims.ios, sims.android] : []" :key="p.platform" class="mt-3 rounded-xl border border-border" data-testid="sim-tool" :data-platform="p.platform" :data-state="p.job?.state ?? p.state">
      <div class="flex gap-3 px-4 py-3">
        <span class="grid size-9 shrink-0 place-items-center rounded-lg bg-secondary text-muted-foreground"><Smartphone :size="18" :stroke-width="1.75" /></span>
        <div class="min-w-0 flex-1">
          <div class="font-medium">{{ p.platform === 'ios' ? 'iOS Simulator' : 'Android Emulator' }}</div>
          <p class="text-[13px] leading-[18px] text-muted-foreground">
            {{ p.platform === 'ios' ? 'Run and test iPhone and iPad apps: watch them live in Devices, tap and type, and let bots drive them.' : 'Run and test Android apps the same way, without Android Studio.' }}
          </p>
          <p v-if="p.state === 'ready'" class="mt-1 text-[13px] leading-[18px] text-muted-foreground">Ready · {{ p.devices.length }} {{ p.devices.length === 1 ? 'device' : 'devices' }}</p>
          <SimSetup v-else :host="host" :platform="p" class="mt-1" />
        </div>
        <UiButton v-if="p.devices.length" size="sm" variant="secondary" class="shrink-0" data-testid="sim-open-devices" @click="app.devicesOpen = true">Open Devices</UiButton>
      </div>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="local-tool-error">{{ error }}</p>
  </SettingsGroup>
</template>
