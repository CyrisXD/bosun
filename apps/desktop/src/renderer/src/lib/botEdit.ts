// Saving a bot's fields and settings from the settings sections.
import type { Bot, BotSettings, BotUpdate, Loose } from '@bosun/client'
import { ref } from 'vue'
import type { HostConn } from '../store'

export const FIELD =
  'selectable h-8 w-full max-w-[280px] rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
export const WIDE = FIELD.replace(' max-w-[280px]', '')
export const AREA =
  'selectable scroll w-full resize-y rounded-lg border border-input bg-transparent px-2.5 py-1.5 outline-none placeholder:text-faint-foreground focus:border-ring'
export const LIST = 'divide-y divide-border rounded-xl border border-border'

export function useBotEdit(props: { host: HostConn; bot: Bot }) {
  const error = ref('')
  /** Save fields of the open bot, or of `id` when the save was asked for before another bot was opened. */
  async function update(patch: Omit<Loose<BotUpdate>, 'id'>, id = props.bot.id, host = props.host): Promise<void> {
    error.value = ''
    try {
      const saved = await host.client.call('bot.update', { id, ...patch })
      // Show the stored value at once, not after the daemon's change signal.
      const i = host.bots.findIndex((b) => b.id === saved.id)
      if (i >= 0) host.bots[i] = saved
    } catch (e) {
      // An answer that comes after another bot was opened is not that bot's error.
      if (props.bot.id === id) error.value = (e as Error).message
    }
  }
  /** Change some of the bot's settings; the rest stay. */
  const set = (part: Partial<BotSettings>): Promise<void> => update({ settings: { ...props.bot.settings, ...part } })
  return { error, update, set }
}
