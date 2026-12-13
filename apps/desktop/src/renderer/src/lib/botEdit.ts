// Saving a bot's fields and settings from the settings sections.
import type { Bot, BotSettings, BotUpdate, Loose } from '@bosun/client'
import { ref } from 'vue'
import type { HostConn } from '../store'

export const FIELD =
  'selectable h-8 w-full max-w-[280px] rounded-lg border border-input bg-transparent px-2.5 outline-none placeholder:text-faint-foreground focus:border-ring'
export const WIDE = FIELD.replace(' max-w-[280px]', '')
export const AREA =
  'selectable scroll w-full resize-y rounded-lg border border-input bg-transparent px-2.5 py-1.5 outline-none placeholder:text-faint-foreground focus:border-ring'
/** A group of rows. Inside a panel fold it loses its frame (no boxes inside boxes): see PanelSection. */
export const LIST = 'settings-list divide-y divide-border rounded-xl border border-border'
/** One row of a LIST that is not a SettingsRow: a name (and a line under it), then its controls. */
export const ROW = 'flex min-h-[52px] items-center gap-3 px-4 py-2'
/** What a LIST shows when it has nothing in it yet. */
export const EMPTY = 'settings-empty flex min-h-[52px] items-center rounded-xl border border-dashed border-input px-4 text-[13px] leading-[18px] text-muted-foreground'
/** A small square button with only an icon: remove, delete. */
export const ICON = 'grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground'
/** An add form under a list. */
export const ADD = 'flex items-center gap-2 pt-2'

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
