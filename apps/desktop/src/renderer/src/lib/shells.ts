// The owner's own shells for the bot on screen: their login shell in the bot's folder (a project's
// folder, or the bot's work folder). Listed in the Terminal mode as "Shell" tabs; the daemon
// runs them and says `changed {shells}` when one opens or ends.
import type { Shell } from '@bosun/client'
import { reactive, watch } from 'vue'
import { app, onChanged, selectedBot, selectedHost, setView } from '../store'

export const shells = reactive({
  /** `host:bot` of what is loaded. */
  key: '',
  list: [] as Shell[],
  error: '',
})

const keyNow = (): string => (selectedHost.value && selectedBot.value ? `${selectedHost.value.key}:${selectedBot.value.id}` : '')

export async function loadShells(): Promise<void> {
  const host = selectedHost.value
  const bot = selectedBot.value
  const key = keyNow()
  if (!host || !bot) return
  if (shells.key !== key) Object.assign(shells, { key, list: [], error: '' })
  // An older host has no shells.
  const list = await host.client.call('shell.list', { bot_id: bot.id }).catch(() => null)
  if (list && shells.key === key) shells.list = list
}

/** Open a new shell for the bot on screen and show it. */
export async function openShell(): Promise<void> {
  const host = selectedHost.value
  const bot = selectedBot.value
  if (!host || !bot) return
  setView('terminal')
  shells.error = ''
  try {
    const shell = await host.client.call('shell.start', { bot_id: bot.id })
    if (keyNow() === `${host.key}:${bot.id}`) {
      if (!shells.list.some((s) => s.id === shell.id)) shells.list.push(shell)
      app.terminal = `sh:${shell.id}`
    }
  } catch (e) {
    shells.error = e instanceof Error ? e.message : String(e)
  }
}

export async function closeShell(id: string): Promise<void> {
  const host = selectedHost.value
  if (!host) return
  shells.list = shells.list.filter((s) => s.id !== id)
  await host.client.call('shell.close', { id }).catch(() => undefined)
}

watch(keyNow, (k) => k && void loadShells(), { immediate: true })
onChanged((hostKey, topic) => {
  if ((topic === 'shells' || topic === '*') && hostKey === selectedHost.value?.key) void loadShells()
})
