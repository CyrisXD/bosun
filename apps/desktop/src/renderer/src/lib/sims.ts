// The device each agent uses, for its panel's Simulator mode. The daemon says `sim:<botId>`
// whenever an agent boots, reads or touches a device (or the owner picks one in its panel): the
// panel goes there unless the owner is busy in another mode, like the browser.
import { reactive } from 'vue'
import { app, attention, onChanged, type HostConn } from '../store'

/** Chat key (`host:botId`) → the device id it uses ('' when none yet). */
export const usedDevice = reactive<Record<string, string>>({})

export async function readUsed(host: HostConn, botId: string): Promise<string> {
  const id = (await host.client.call('sim.used', { bot_id: botId }).catch(() => null)) ?? ''
  usedDevice[`${host.key}:${botId}`] = id
  return id
}

onChanged((hostKey, topic) => {
  if (!topic.startsWith('sim:')) return
  const host = app.hosts.find((h) => h.key === hostKey)
  const botId = topic.slice(4)
  if (!host) return
  void readUsed(host, botId).then(() => {
    const bot = host.bots.find((b) => b.id === botId)
    attention('device', `${host.key}:${botId}`, bot?.name ?? 'the agent')
  })
})
