// One chat as an app holds it, and how live events change it. Shared by every app so a reply
// streams the same way everywhere.
import type { Block, ChatEvent, Message } from './generated/proto'

export interface ChatState {
  messages: Message[]
  loaded: boolean
  /** Older messages exist on the daemon. */
  more: boolean
}

/** Put a message in its place by `seq`, or replace the copy that is there. */
export function upsertMessage(chat: ChatState, m: Message): void {
  const i = chat.messages.findIndex((x) => x.id === m.id)
  if (i >= 0) {
    // A streaming message is ahead of the stored copy: don't let a re-read roll it back.
    if (chat.messages[i]!.status === 'streaming' && m.status === 'streaming') return
    chat.messages[i] = m
  } else {
    chat.messages.push(m)
    chat.messages.sort((a, b) => a.seq - b.seq)
  }
}

/**
 * Take in a re-read of a chat's newest messages. A chat that was cleared since has a divider
 * (a `cleared` block) the copy does not: what came before it is archived, so it goes.
 */
export function mergeFresh(chat: ChatState, fresh: Message[], page: number): void {
  const divider = [...fresh].reverse().find((m) => m.blocks.some((b) => b.type === 'cleared'))
  if (divider && !chat.messages.some((m) => m.id === divider.id)) {
    chat.messages = chat.messages.filter((m) => m.seq > divider.seq)
    chat.more = fresh.length === page && fresh[0]!.seq < divider.seq
  }
  for (const m of fresh) upsertMessage(chat, m)
}

/**
 * Applies live events to chats. Text arrives in many small pieces: they are collected and
 * applied once per frame (`schedule` runs the flush; by default the next animation frame).
 */
export function chatEvents(schedule: (flush: () => void) => void = (flush) => requestAnimationFrame(flush)): {
  apply: (chat: ChatState, e: ChatEvent) => void
  flush: () => void
} {
  const pending = new Map<string, { chat: ChatState; text: string }>()
  let queued = false

  function flush(): void {
    queued = false
    for (const [id, { chat, text }] of pending) {
      const m = chat.messages.find((x) => x.id === id)
      if (!m) continue
      const last = m.blocks[m.blocks.length - 1]
      if (last?.type === 'text') last.text += text
      else m.blocks.push({ type: 'text', text: text.replace(/^\n+/, '') })
    }
    pending.clear()
  }

  function apply(chat: ChatState, e: ChatEvent): void {
    switch (e.type) {
      case 'turn_started':
        upsertMessage(chat, e.message)
        break
      case 'text': {
        const p = pending.get(e.message_id)
        if (p) p.text += e.text
        else pending.set(e.message_id, { chat, text: e.text })
        if (!queued) {
          queued = true
          schedule(flush)
        }
        break
      }
      case 'tool_step': {
        const m = chat.messages.find((x) => x.id === e.message_id)
        if (!m) break
        if (m.blocks[0]?.type !== 'tools') m.blocks.unshift({ type: 'tools', steps: [], duration_ms: 0 })
        const tools = m.blocks[0] as Extract<Block, { type: 'tools' }>
        tools.steps.push(e.step)
        break
      }
      case 'block': {
        flush()
        const m = chat.messages.find((x) => x.id === e.message_id)
        if (m) m.blocks[e.index] = e.block
        break
      }
      case 'done': {
        pending.delete(e.message.id)
        const i = chat.messages.findIndex((x) => x.id === e.message.id)
        if (i >= 0) chat.messages[i] = e.message
        else upsertMessage(chat, e.message)
        break
      }
      case 'error':
        break
    }
  }
  return { apply, flush }
}
