// Unread replies. The daemon keeps, per chat, the last message the owner has seen (shared by every
// app and phone on the host); this file says when the owner has seen one here, and keeps the Dock
// badge. A chat is read when it is on screen in the focused window, scrolled to its newest message.
import type { Bot, Group } from '@bosun/client'
import { computed, ref, watch } from 'vue'
import { type HostConn, app, needsYou, selectedBot, selectedChat, selectedChatId, selectedGroup, selectedHost } from '../store'

/** Whether the owner is looking at this window. Under the tests the window is never focused, so it
 * starts looked at and a test can blur it. */
export const looking = ref(!!window.bosunShell?.e2e || (document.hasFocus() && document.visibilityState === 'visible'))
const update = (): void => void (looking.value = document.visibilityState === 'visible' && (document.hasFocus() || !!window.bosunShell?.e2e))
window.addEventListener('focus', () => void (looking.value = document.visibilityState === 'visible'))
window.addEventListener('blur', () => void (looking.value = false))
document.addEventListener('visibilitychange', update)

export const unreadOf = (x: Bot | Group | null | undefined): number => x?.unread ?? 0

/** A row in the list shows unread, except the chat on screen while the owner looks at it: that one
 * is being read, and a reply landing there must not flash the mark. */
export function showsUnread(host: HostConn, x: Bot | Group): boolean {
  if (!unreadOf(x)) return false
  const open = app.sel?.host === host.key && ('chat_id' in x ? app.sel.botId === x.id : app.sel.groupId === x.id)
  return !(open && looking.value)
}

export async function markRead(host: HostConn, chatId: string, seq?: number): Promise<void> {
  await host.client.call('chat.read', seq === undefined ? { chat_id: chatId } : { chat_id: chatId, seq }).catch(() => undefined)
}
export async function markUnread(host: HostConn, chatId: string): Promise<void> {
  await host.client.call('chat.unread', { chat_id: chatId }).catch(() => undefined)
}

/** For the chat view: marks the chat read when the owner can see its newest finished message.
 * `atBottom` says whether the list is scrolled to the end; call `check` when that changes. */
export function useReadMark(atBottom: () => boolean): { check: () => void } {
  // What was sent for the chat on screen. A "Mark as unread" on it stays until the owner comes back.
  let sent = ''
  const unread = computed(() => unreadOf(selectedGroup.value ?? selectedBot.value))
  function check(): void {
    const host = selectedHost.value
    const chatId = selectedChatId.value
    if (!host || !chatId || !unread.value || !looking.value || !atBottom()) return
    const done = (selectedChat.value?.messages ?? []).filter((m) => m.status !== 'streaming')
    const seq = done[done.length - 1]?.seq
    if (seq === undefined) return
    const key = `${host.key}:${chatId}:${seq}`
    if (sent === key) return
    sent = key
    void markRead(host, chatId, seq)
  }
  watch(selectedChatId, () => (sent = ''))
  watch([unread, looking, selectedChatId, () => selectedChat.value?.messages.length, () => selectedChat.value?.messages.at(-1)?.status], () => check(), {
    flush: 'post',
  })
  return { check }
}

/** Chats that need the owner or have unread replies, on every host: the Dock's number. */
const badge = computed(() =>
  app.hosts.reduce(
    (n, host) => n + host.bots.filter((b) => b.unread > 0 || needsYou(host, b)).length + host.groups.filter((g) => g.unread > 0 || host.cards.some((c) => c.chat_id === g.id)).length,
    0,
  ),
)
watch(badge, (n) => void window.bosunShell?.setBadge(n).catch(() => undefined), { immediate: true })
