// `/` in a composer: the bot's skills and Bosun's own commands, what a typed `/word` matches,
// and how a sent message is read (a whole command, or `//` for a literal slash). Shared by the
// desktop and phone apps. Unknown `/words` are the owner's words: they are sent as they are.
import type { BotSkill, BudgetState } from '@bosun/client'
import { budgetWarning, usd } from './cost'

export type SlashCommand = 'clear' | 'compact' | 'model' | 'thinking' | 'approvals' | 'remember' | 'forget' | 'usage' | 'stop'

export interface SlashOption {
  kind: 'skill' | 'command'
  name: string
  description: string
  /** What the command takes after its name, in words ("fact"). */
  arg?: string
  /** A group member's skill: the bot that has it (picking it tags that bot so it answers). */
  bot?: { id: string; name: string; colour: string; label: string }
}

export const COMMANDS: { name: SlashCommand; description: string; arg?: string }[] = [
  { name: 'clear', description: 'Clear the chat; what matters goes to memory' },
  { name: 'compact', description: 'Shrink what the agent carries now' },
  { name: 'model', description: 'Change the harness and model' },
  { name: 'thinking', description: 'Change how hard it thinks' },
  { name: 'approvals', description: 'Change when it asks before acting' },
  { name: 'remember', description: 'Add a line to memory', arg: 'fact' },
  { name: 'forget', description: 'Open memory to take a line out' },
  { name: 'usage', description: 'What this agent has spent' },
  { name: 'stop', description: 'Stop the reply that is running' },
]
const NAMES = new Set<string>(COMMANDS.map((c) => c.name))

/**
 * Everything `/` offers: skills first (in a group, each member's own, by member), then the
 * commands this app can run (`commands`, in the order of `COMMANDS`).
 */
export function slashOptions(o: { skills: readonly { bot?: SlashOption['bot']; skills: readonly BotSkill[] }[]; commands: readonly SlashCommand[] }): SlashOption[] {
  const out: SlashOption[] = []
  for (const s of o.skills) for (const k of s.skills) out.push({ kind: 'skill', name: k.name, description: k.description, bot: s.bot })
  for (const c of COMMANDS) if (o.commands.includes(c.name)) out.push({ kind: 'command', ...c })
  return out
}

/** How well `query` fits: lower is better, null is no fit. Name start, then name part, then letters in order, then the description. */
function rank(o: SlashOption, q: string): number | null {
  if (!q) return 0
  const name = o.name.toLowerCase()
  if (name.startsWith(q)) return 0
  if (name.split(/[-_:\s]/).some((w) => w.startsWith(q))) return 1
  if (name.includes(q)) return 2
  let at = 0
  for (const ch of name) if (ch === q[at]) at++
  if (at === q.length) return 3
  if (o.description.toLowerCase().includes(q)) return 4
  return null
}

/** The options a typed `/query` matches: skills, then commands, each best fit first. */
export function filterSlash(options: readonly SlashOption[], query: string, limit = 12): SlashOption[] {
  const q = query.toLowerCase()
  return options
    .map((o, i) => ({ o, i, r: rank(o, q) }))
    .filter((x): x is { o: SlashOption; i: number; r: number } => x.r !== null)
    .sort((a, b) => (a.o.kind === b.o.kind ? 0 : a.o.kind === 'skill' ? -1 : 1) || a.r - b.r || a.i - b.i)
    .slice(0, limit)
    .map((x) => x.o)
}

/** The `/word` being typed at the start of a line just before the caret, if any. `//` is not one. */
export function slashAt(before: string): { start: number; query: string } | null {
  const m = /(^|\n)\/([\p{L}\p{N}_:-]*)$/u.exec(before)
  return m ? { start: before.length - (m[2] ?? '').length - 1, query: m[2] ?? '' } : null
}

/** A message that is one of Bosun's commands, typed whole: `/stop`, `/remember the fact`. */
export function commandIn(text: string): { name: SlashCommand; arg: string } | null {
  const m = /^\/([a-z]+)(?:\s+([\s\S]*))?$/.exec(text.trim())
  if (!m || !NAMES.has(m[1]!)) return null
  const name = m[1] as SlashCommand
  const arg = (m[2] ?? '').trim()
  const takes = COMMANDS.find((c) => c.name === name)!.arg
  // `/stop now` is not `/stop`: a command that takes nothing is only itself.
  if (!takes && arg) return null
  return { name, arg }
}

/** `//` at the start sends a literal slash: `//etc/hosts` is sent as `/etc/hosts`. */
export function literalSlash(text: string): string {
  return text.startsWith('//') ? text.slice(1) : text
}

/** `/usage`: what a bot has spent, in one line, with its budget's warning when it is close. */
export function spendLine(name: string, s: BudgetState): string {
  const line = `${name} has spent ${usd(s.today_usd)} today and ${usd(s.month_usd)} this month.`
  const warn = budgetWarning(s, name)
  return warn ? `${line} ${warn}` : line
}
