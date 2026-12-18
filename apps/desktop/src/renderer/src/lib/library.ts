// What the Library pages and a bot's "Skills and tools" section say about an item.
import type { Bot, LibraryItem } from '@bosun/client'

export type LibraryKind = 'skill' | 'mcp' | 'tool'

export const KIND_LABEL: Record<LibraryKind, string> = { skill: 'Skills', mcp: 'MCP servers', tool: 'Tools' }

/** "3.1k" for 3100. */
export function tokenCount(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10_000 ? 0 : 1)}k` : `${n}`
}

/** What an item costs a bot that has it, in words. */
export function costText(item: LibraryItem): string {
  if (item.source === 'builtin') return `~${tokenCount(item.tokens)} tokens a turn`
  if (item.kind === 'mcp') return item.tokens ? `~${tokenCount(item.tokens)} tokens a turn` : 'Test to measure'
  return `~${tokenCount(item.tokens)} tokens until used`
}

/** The bots that have an item. */
export function usersOf(item: LibraryItem, bots: Bot[]): Bot[] {
  if (item.assign === 'all') return bots
  if (item.assign === 'some') return bots.filter((b) => item.bot_ids.includes(b.id))
  return []
}

export function usedByText(item: LibraryItem, bots: Bot[]): string {
  if (item.assign === 'all') return 'All agents'
  const n = usersOf(item, bots).length
  return n === 0 ? 'None' : n === 1 ? (usersOf(item, bots)[0]?.name ?? '1 agent') : `${n} agents`
}

export function has(item: LibraryItem, botId: string): boolean {
  return item.assign === 'all' || (item.assign === 'some' && item.bot_ids.includes(botId))
}

/** A health dot's colour and what it means, or null for none. */
export function healthOf(item: LibraryItem): { dot: string; label: string } | null {
  switch (item.health) {
    case 'ok':
      return { dot: 'bg-success', label: `Connected${item.health_note ? ` · ${item.health_note}` : ''}` }
    case 'failing':
      return { dot: 'bg-destructive', label: `Failing${item.health_note ? `: ${item.health_note}` : ''}` }
    case 'installed':
      return { dot: 'bg-success', label: `Installed${item.health_note ? ` · ${item.health_note}` : ''}` }
    case 'needs_model':
      return { dot: 'bg-warning', label: 'Needs a model' }
    case 'missing':
      return { dot: 'bg-faint-foreground', label: 'Not installed' }
    case 'unsupported':
      return { dot: 'bg-faint-foreground', label: item.health_note || 'Not on this machine' }
    default:
      return item.kind === 'mcp' ? { dot: 'bg-faint-foreground', label: 'Not tested yet' } : null
  }
}

/** Bots grouped the way the switches show them. */
export function botGroups(bots: Bot[]): { label: string; bots: Bot[] }[] {
  const groups = [
    { label: 'Projects', bots: bots.filter((b) => b.kind === 'project') },
    { label: 'Agents', bots: bots.filter((b) => b.kind === 'personal' || b.kind === 'main') },
    { label: 'Automations', bots: bots.filter((b) => b.kind === 'automation') },
  ]
  return groups.filter((g) => g.bots.length)
}

export function sourceText(item: LibraryItem): string {
  if (item.source === 'builtin') return 'Built into Bosun'
  return item.source === 'project' ? `From the project ${item.project_name}` : ''
}

/** Bosun's own tools the main bot always keeps (the daemon refuses to switch them off). */
const MAIN_KEEPS = ['builtin:messaging', 'builtin:vault']
export function locked(item: LibraryItem, bot: Bot): boolean {
  return bot.kind === 'main' && MAIN_KEEPS.includes(item.id)
}
