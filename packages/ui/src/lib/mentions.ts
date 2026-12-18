// Tags in a message: what `@` offers in a composer, which tags a message holds when it is sent,
// and how a sent message splits into text and chips. Shared by the desktop and phone apps.
import type { Block, Bot, MentionRef, Project } from '@bosun/client'

export interface MentionOption {
  kind: 'bot' | 'project' | 'everyone'
  id: string
  name: string
  colour: string
  /** What goes after the `@` in the text. */
  label: string
  /** The kind, in words: "In this group", "Bot", "Project"... */
  detail: string
  /** A project's lucide icon name. */
  icon?: string
}

export type MentionBlock = Extract<Block, { type: 'mention' }>

const KIND: Record<string, string> = { personal: 'Agent', automation: 'Automation', project: 'Project manager', main: 'Main agent' }
const squash = (name: string) => name.replace(/\s+/g, '')

/**
 * What `@` offers. In a group its members come first (they pick who answers) and "Everyone";
 * then the host's other bots and its projects. A project stands for its manager, so managers are
 * not offered on their own, and the main bot (only the owner talks to it) is not offered at all.
 * `self` is the bot whose chat this is: it is not offered, nor its own project.
 */
export function mentionOptions(o: { bots: readonly Bot[]; projects: readonly Project[]; members?: readonly Bot[]; self?: Bot | null }): MentionOption[] {
  const members = o.members ?? []
  const first = (n: string) => n.split(' ')[0] ?? n
  // A member is written by first name, or the whole name without spaces when two share it.
  const handle = (n: string) => (members.filter((m) => first(m.name).toLowerCase() === first(n).toLowerCase()).length > 1 ? squash(n) : first(n))
  const out: MentionOption[] = members.map((m) => ({ kind: 'bot', id: m.id, name: m.name, colour: m.colour, label: handle(m.name), detail: 'In this group' }))
  if (members.length) out.push({ kind: 'everyone', id: '', name: 'Everyone', colour: '', label: 'everyone', detail: 'Every member' })
  const inGroup = new Set(members.map((m) => m.id))
  for (const b of o.bots) {
    if (inGroup.has(b.id) || b.id === o.self?.id || b.kind === 'main' || b.kind === 'project') continue
    out.push({ kind: 'bot', id: b.id, name: b.name, colour: b.colour, label: squash(b.name), detail: KIND[b.kind] ?? 'Agent' })
  }
  for (const p of o.projects) {
    if (p.id === o.self?.project_id) continue
    out.push({ kind: 'project', id: p.id, name: p.name, colour: p.colour, label: squash(p.name), detail: 'Project', icon: p.icon })
  }
  return out
}

/** The options a typed `@query` matches: by label, or by the start of any word of the name. */
export function filterMentions(options: readonly MentionOption[], query: string, limit = 8): MentionOption[] {
  const q = query.toLowerCase()
  const hit = (o: MentionOption) => o.label.toLowerCase().startsWith(q) || o.name.toLowerCase().split(/\s+/).some((w) => w.startsWith(q)) || o.name.toLowerCase().startsWith(q)
  return options.filter(hit).slice(0, limit)
}

/** The `@word` being typed just before the caret, if any. */
export function mentionAt(before: string): { start: number; query: string } | null {
  const m = /(^|\s)@([\p{L}\p{N}_-]*)$/u.exec(before)
  return m ? { start: before.length - (m[2] ?? '').length - 1, query: m[2] ?? '' } : null
}

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
/** `@label` standing alone: after the start or a space, not followed by more of a name. */
const tagged = (labels: string[], flags: string) => new RegExp(`(^|\\s)@(${labels.map(escape).join('|')})(?![\\p{L}\\p{N}_-])`, flags)

/** The bots and projects a message tags, typed or picked, for `chat.send`. "Everyone" is not one. */
export function mentionsIn(text: string, options: readonly MentionOption[]): MentionRef[] {
  const out: MentionRef[] = []
  for (const o of options) {
    if (o.kind === 'everyone' || out.some((r) => r.id === o.id)) continue
    if (tagged([o.label], 'iu').test(text)) out.push({ kind: o.kind, id: o.id, label: o.label })
  }
  return out
}

export type Segment = { text: string } | { text: string; mention: MentionBlock }

/** A sent message's text split into plain runs and its tags, so the tags can be drawn as chips. */
export function mentionSegments(text: string, mentions: readonly MentionBlock[]): Segment[] {
  if (!mentions.length) return [{ text }]
  const byLabel = new Map(mentions.map((m) => [m.label.toLowerCase(), m]))
  const labels = [...byLabel.keys()].sort((a, b) => b.length - a.length)
  const re = tagged(labels, 'giu')
  const out: Segment[] = []
  let at = 0
  for (const m of text.matchAll(re)) {
    const start = (m.index ?? 0) + (m[1] ?? '').length
    if (start > at) out.push({ text: text.slice(at, start) })
    const label = m[2] ?? ''
    out.push({ text: `@${label}`, mention: byLabel.get(label.toLowerCase())! })
    at = start + label.length + 1
  }
  if (at < text.length) out.push({ text: text.slice(at) })
  return out
}
