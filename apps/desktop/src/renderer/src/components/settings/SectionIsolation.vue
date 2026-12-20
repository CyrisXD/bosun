<script setup lang="ts">
// Where the bot's agent runs and what it can reach: on this computer like any app, in a sandbox,
// or in a small computer of its own. Written for someone who has never heard of a sandbox: each
// choice says what the bot can and can't do, and "How this works" explains it with a picture
// anyone knows (a helper in your house). Levels this machine can't run are shown with the reason.
import type { Bot, IsolationSupport } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Check, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { ADD, FIELD, ICON, LIST, ROW, useBotEdit } from '../../lib/botEdit'
import type { HostConn } from '../../store'
import EmptyState from './EmptyState.vue'
import Segmented from './Segmented.vue'
import SettingsGroup from './SettingsGroup.vue'

const props = defineProps<{ host: HostConn; bot: Bot }>()
const { error, set } = useBotEdit(props)

type Level = '' | 'sandboxed' | 'vm'
const LEVELS: { value: Level; title: string; line: string; can: string[]; cannot: string[] }[] = [
  {
    value: '',
    title: 'On this computer',
    line: 'Works like any app you run. Best for your own projects.',
    can: ['Everything you can do on this computer', 'Mac tools like Xcode and the Simulator'],
    cannot: [],
  },
  {
    value: 'sandboxed',
    title: 'In a sandbox',
    line: 'Works in its own folders. Your other files, passwords and keys are out of reach.',
    can: ['Its project and its own folder', 'Websites on the internet'],
    cannot: ['Your other files, passwords and keys', 'Other devices on your network'],
  },
  {
    value: 'vm',
    title: 'In its own computer',
    line: 'A small separate computer just for this agent. The safest choice.',
    can: ['Its project and its own folder', 'Websites on the internet'],
    cannot: ['Anything else on this computer', 'Mac-only tools like Xcode'],
  },
]

const support = ref<IsolationSupport | null>(null)
watch(
  () => props.host,
  async (h) => (support.value = await h.client.call('host.isolation').catch(() => null)),
  { immediate: true },
)
const why = (l: Level): string | null => (l === 'sandboxed' ? (support.value?.sandboxed ?? null) : l === 'vm' ? (support.value?.vm ?? null) : null)

// The VM level only lacks microsandbox: one button installs the pinned release, checksums checked.
const settingUp = ref(false)
const setupError = ref('')
async function setUp(): Promise<void> {
  settingUp.value = true
  setupError.value = ''
  try {
    support.value = await props.host.client.call('host.vm_setup')
  } catch (e) {
    setupError.value = (e as Error).message
  }
  settingUp.value = false
}

const level = computed(() => (props.bot.settings.isolation || '') as Level)
const pick = (l: Level): void => {
  if (l !== level.value && !why(l)) void set({ isolation: l })
}

// ---- the VM's size ----
const MEMORY = [1024, 2048, 4096, 8192].map((mb) => ({ value: String(mb), label: `${mb / 1024} GB`, attrs: { 'data-vm-memory': String(mb) } }))
const CPUS = [1, 2, 4].map((n) => ({ value: String(n), label: String(n), attrs: { 'data-vm-cpus': String(n) } }))
const memory = computed(() => String(props.bot.settings.vm_memory_mb || 2048))
const cpus = computed(() => String(props.bot.settings.vm_cpus || 2))

const dir = ref('')
const site = ref('')
async function addDir(): Promise<void> {
  const d = dir.value.trim()
  if (!d) return
  await set({ allow_dirs: [...props.bot.settings.allow_dirs, d] })
  if (!error.value) dir.value = ''
}
async function addSite(): Promise<void> {
  const s = site.value.trim()
  if (!s) return
  await set({ allow_sites: [...props.bot.settings.allow_sites, s] })
  if (!error.value) site.value = ''
}
</script>

<template>
  <div data-testid="isolation">
    <SettingsGroup hint="Choose how much of this computer the agent can reach.">
      <template #more>
        <p>Think of the agent as a helper you've hired to work in your home.</p>
        <p class="mt-2"><strong class="font-medium text-foreground">On this computer</strong> gives them a key to the whole house. They can open any drawer, use your accounts and get things done fast. Fine for someone you trust with your own work.</p>
        <p class="mt-2"><strong class="font-medium text-foreground">In a sandbox</strong> gives them one room. They can use everything in it and phone out, but the rest of the house is locked: your files, passwords and saved logins stay out of reach, and so do the other devices at home.</p>
        <p class="mt-2"><strong class="font-medium text-foreground">In its own computer</strong> gives them a shed in the garden with its own tools. Nothing they do there can touch the house. Safest, but they can't use the Mac-only tools inside.</p>
        <p class="mt-2">You can change this any time. It takes effect on the agent's next message.</p>
      </template>
      <div class="grid gap-2" role="radiogroup" aria-label="Where the agent runs">
        <button
          v-for="l in LEVELS" :key="l.value" type="button" role="radio" :aria-checked="level === l.value" :aria-disabled="!!why(l.value)"
          data-testid="isolation-level" :data-level="l.value || 'host'"
          class="rounded-xl border px-4 py-3 text-left transition-colors duration-150"
          :class="[level === l.value ? 'border-ring bg-secondary' : 'border-border hover:bg-accent/50', why(l.value) && 'cursor-not-allowed opacity-60 hover:bg-transparent']"
          @click="pick(l.value)">
          <div class="flex items-center gap-2">
            <span class="grid size-4 shrink-0 place-items-center rounded-full border" :class="level === l.value ? 'border-foreground' : 'border-input'">
              <span v-if="level === l.value" class="size-2 rounded-full bg-foreground" />
            </span>
            <span class="font-medium">{{ l.title }}</span>
          </div>
          <p class="mt-1 pl-6 text-[13px] leading-[18px] text-muted-foreground">{{ l.value === 'vm' && support?.vm_setup ? `${l.line} It needs microsandbox, a small free program, set up first.` : (why(l.value) ?? l.line) }}</p>
          <div v-if="l.value === 'vm' && support?.vm_setup" class="mt-2 flex flex-wrap items-center gap-2 pl-6" @click.stop>
            <UiButton size="sm" variant="secondary" :disabled="settingUp" data-testid="vm-setup" @click="setUp">{{ settingUp ? 'Setting up… (about a minute)' : 'Set up' }}</UiButton>
            <span v-if="setupError" class="text-[13px] text-destructive" data-testid="vm-setup-error">{{ setupError }}</span>
          </div>
          <ul v-if="!why(l.value)" class="mt-2 grid gap-0.5 pl-6 text-[13px] leading-[18px]">
            <li v-for="c in l.can" :key="c" class="flex items-start gap-1.5"><Check :size="13" class="mt-[3px] shrink-0 text-muted-foreground" />{{ c }}</li>
            <li v-for="c in l.cannot" :key="c" class="flex items-start gap-1.5 text-muted-foreground"><X :size="13" class="mt-[3px] shrink-0" />{{ c }}</li>
          </ul>
        </button>
      </div>
    </SettingsGroup>

    <SettingsGroup
      v-if="level === 'vm'" title="Its computer's size"
      hint="The most it may use. Memory it isn't using goes back to this computer. A change applies on its next message, with a quick restart.">
      <template #more>
        <p>About 1 GB is plenty for an agent that chats and runs small scripts. Give it 2 GB if it uses a browser, and 4 GB or more to build and run big projects.</p>
      </template>
      <div :class="LIST">
        <div :class="ROW">
          <span class="min-w-0 flex-1">Memory</span>
          <Segmented :model-value="memory" label="Memory" :options="MEMORY" @update:model-value="(v) => set({ vm_memory_mb: Number(v) })" />
        </div>
        <div :class="ROW">
          <span class="min-w-0 flex-1">Processors</span>
          <Segmented :model-value="cpus" label="Processors" :options="CPUS" @update:model-value="(v) => set({ vm_cpus: Number(v) })" />
        </div>
      </div>
    </SettingsGroup>

    <template v-if="level === 'sandboxed'">
      <SettingsGroup title="Other folders it may change" hint="Its project and its own folder are always open to it. Add any other folder it needs.">
        <div v-if="bot.settings.allow_dirs.length" :class="LIST">
          <div v-for="d in bot.settings.allow_dirs" :key="d" :class="ROW" data-testid="isolation-dir">
            <span class="selectable min-w-0 flex-1 truncate font-mono text-[13px]">{{ d }}</span>
            <button type="button" :class="ICON" :aria-label="`Remove ${d}`" @click="set({ allow_dirs: bot.settings.allow_dirs.filter((x) => x !== d) })"><X :size="14" /></button>
          </div>
        </div>
        <EmptyState v-else text="No other folders." />
        <form :class="ADD" @submit.prevent="addDir">
          <input v-model="dir" :class="FIELD" class="font-mono" placeholder="~/Documents/notes" aria-label="Folder" data-testid="isolation-dir-input" />
          <UiButton size="md" type="submit" :disabled="!dir.trim()">Add</UiButton>
        </form>
      </SettingsGroup>

      <SettingsGroup title="Websites it may reach" hint="Leave empty to allow any website. Add sites to allow only those, and their subdomains.">
        <div v-if="bot.settings.allow_sites.length" :class="LIST">
          <div v-for="s in bot.settings.allow_sites" :key="s" :class="ROW" data-testid="isolation-site">
            <span class="selectable min-w-0 flex-1 truncate font-mono text-[13px]">{{ s }}</span>
            <button type="button" :class="ICON" :aria-label="`Remove ${s}`" @click="set({ allow_sites: bot.settings.allow_sites.filter((x) => x !== s) })"><X :size="14" /></button>
          </div>
        </div>
        <EmptyState v-else text="Any website." />
        <form :class="ADD" @submit.prevent="addSite">
          <input v-model="site" :class="FIELD" class="font-mono" placeholder="github.com" aria-label="Website" data-testid="isolation-site-input" />
          <UiButton size="md" type="submit" :disabled="!site.trim()">Add</UiButton>
        </form>
      </SettingsGroup>
    </template>
    <p v-if="error" class="mt-2 text-[13px] text-destructive" data-testid="isolation-error">{{ error }}</p>
  </div>
</template>
