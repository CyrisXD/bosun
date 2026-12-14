// Bots' own pictures. A bot carries a hash of its picture; the picture is fetched once per hash
// from the host the bot lives on and kept here, so every face of that bot shows it.
import type { Bot } from '@bosun/client'
import { reactive, watchEffect } from 'vue'
import type { HostConn } from '../store'

const pictures = reactive<Record<string, string>>({})
const asked = new Set<string>()

/** The picture to draw for a bot, or undefined for its drawn face. */
export function avatarOf(bot: Pick<Bot, 'avatar'> | null | undefined): string | undefined {
  return bot?.avatar ? pictures[bot.avatar] : undefined
}

let hostsOf: () => HostConn[] = () => []

/** The picture of a bot known only by its id, on any connected host. */
export function avatarById(id: string | null | undefined): string | undefined {
  if (!id) return undefined
  for (const h of hostsOf()) {
    const b = h.bots.find((x) => x.id === id)
    if (b) return avatarOf(b)
  }
  return undefined
}

/** Fetches each picture the connected hosts' bots name and this app hasn't got yet. */
export function keepAvatars(hosts: () => HostConn[]): void {
  hostsOf = hosts
  watchEffect(() => {
    for (const host of hosts()) {
      for (const bot of host.bots) {
        const hash = bot.avatar
        if (!hash || pictures[hash] || asked.has(hash)) continue
        asked.add(hash)
        host.client
          .call('bot.avatar', { bot_id: bot.id })
          .then((r) => {
            if (r.data_url) pictures[hash] = r.data_url
            else asked.delete(hash)
          })
          .catch(() => asked.delete(hash))
      }
    }
  })
}

/** After this app set a picture, show it at once. */
export function rememberAvatar(hash: string | null | undefined, dataUrl: string): void {
  if (hash) pictures[hash] = dataUrl
}
