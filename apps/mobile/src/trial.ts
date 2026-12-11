// The trial's script (docs/MOBILE-TRIAL.md). Only a measurement build loads this file. It asks
// the collector on the Mac what to do: pair, report when Home shows data (cold start), or walk
// the measured path. The native spike in apps/ios-native walks the same path.
import { nextTick } from 'vue'
import { frames, mark, painted, taps } from './measure'
import { type Host, app, chatKey, forgetHost, openChat, pairHost, pop, send } from './store'

const url = import.meta.env.VITE_MEASURE_URL ?? ''
const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))
const frame = (): Promise<number> => new Promise((r) => requestAnimationFrame(r))
async function until(ok: () => boolean, ms = 20000): Promise<void> {
  const end = performance.now() + ms
  while (!ok() && performance.now() < end) await sleep(16)
}
const round = (n: number): number => Math.round(n * 10) / 10

export async function run(): Promise<void> {
  const plan = (await fetch(`${url}/next?app=capacitor`).then((r) => r.json())) as { step: string; link?: string }
  if (plan.step === 'pair') {
    // The Keychain outlives a reinstall in the simulator: drop what an earlier run left.
    for (const h of [...app.hosts]) await forgetHost(h.key)
    if (plan.link) await pairHost(plan.link)
    mark('paired')
  }
  await until(() => app.hosts.length > 0 && app.hosts.every((h) => h.loaded))
  await nextTick()
  await painted()
  mark('home-data', { bots: app.hosts[0]?.bots.length ?? 0 })
  if (plan.step === 'run') await walk(app.hosts[0]!)
  if (plan.step === 'chat') await open(app.hosts[0]!, 'Ada')
  if (plan.step === 'type') await typing(app.hosts[0]!)
}

async function open(host: Host, name: string): Promise<number> {
  const bot = host.bots.find((b) => b.name === name)!
  const key = chatKey(host.key, bot.chat_id)
  const t0 = performance.now()
  await openChat(host, { bot })
  await until(() => app.chats[key]?.loaded === true)
  await nextTick()
  await painted()
  return Math.round(performance.now() - t0)
}
async function back(): Promise<void> {
  pop()
  await painted()
}
function scroller(): HTMLElement {
  const all = document.querySelectorAll<HTMLElement>('[data-testid="messages"]')
  return all[all.length - 1]!
}

/** About 1,300 words of markdown, sent to the fake agent to say back two words at a time. */
function longReply(): string {
  const parts: string[] = []
  for (let i = 1; i <= 12; i++) {
    parts.push(`## Part ${i}`)
    parts.push(`The build for part ${i} went through the usual steps: fetch, compile, test and package. Nothing here is new, but it is long enough to make the page work while the words arrive, and that is the point of it. **Bold words**, \`inline code\` and a link to (https://example.com/part/${i}) keep the markdown parser busy on every pass.`)
    parts.push(`- first point of part ${i}, with a few more words to wrap the line on a phone\n- second point, shorter\n- third point with \`code\` in it`)
    parts.push('```ts\nexport function add(a: number, b: number): number {\n  return a + b\n}\n```')
  }
  return parts.join('\n\n')
}

const TEN = ['Ada', 'Juno', 'Bo', 'Cy', 'Di', 'Eli', 'Fay', 'Gus', 'Hal', 'Ivy']

async function walk(host: Host): Promise<void> {
  // Home → chat: a short chat, first time (messages fetched) and again (already here).
  const first = await open(host, 'Ada')
  await back()
  const again = await open(host, 'Ada')
  await back()
  mark('open-small', { first, again })

  // The long chat: open, then scroll all the way up (older messages come in on the way) and
  // back down through everything.
  mark('open-long', { ms: await open(host, 'Long') })
  const el = scroller()
  await frames('scroll-up', async () => {
    let still = 0
    while (still < 45) {
      const height = el.scrollHeight
      el.scrollTop -= 48
      await frame()
      still = el.scrollTop <= 0 && el.scrollHeight === height ? still + 1 : 0
    }
  })
  mark('long-loaded', { rows: el.firstElementChild?.children.length ?? 0, height: el.scrollHeight })
  await frames('scroll-down', async () => {
    while (el.scrollHeight - el.scrollTop - el.clientHeight > 1) {
      el.scrollTop += 48
      await frame()
    }
  })
  // A real finger, when someone is there: swipe now and frames are counted for 5 s from the
  // first movement. With nobody there it moves on after 15 s and `px` below is 0.
  mark('flick-ready')
  const from = el.scrollTop
  await new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, 15000)
    el.addEventListener('scroll', () => (clearTimeout(timer), resolve()), { once: true, passive: true })
  })
  await frames('flick', () => sleep(5000))
  mark('flick-moved', { px: Math.round(Math.abs(el.scrollTop - from)) })
  await back()

  // A long reply streaming in: time from a piece of text arriving on the socket to the frame
  // that shows it, and the frames while it runs.
  await open(host, 'Stream')
  const bot = host.bots.find((b) => b.name === 'Stream')!
  const chat = app.chats[chatKey(host.key, bot.chat_id)]!
  const waits: number[] = []
  let waiting: number[] = []
  let queued = false
  taps['text-in'] = () => {
    waiting.push(performance.now())
    if (queued) return
    queued = true
    requestAnimationFrame(() => {
      const batch = waiting
      waiting = []
      queued = false
      setTimeout(() => {
        const now = performance.now()
        for (const t of batch) waits.push(now - t)
      }, 0)
    })
  }
  const t0 = performance.now()
  await frames('stream-frames', async () => {
    await send(host, bot.chat_id, `[[say:${longReply()}]]`)
    await until(() => {
      const last = chat.messages[chat.messages.length - 1]
      return last?.role === 'bot' && last.status === 'done'
    }, 60000)
    await painted()
  })
  taps['text-in'] = undefined
  const sorted = [...waits].sort((a, b) => a - b)
  mark('stream', {
    ms: Math.round(performance.now() - t0),
    pieces: sorted.length,
    median: round(sorted[Math.floor(sorted.length / 2)] ?? 0),
    p95: round(sorted[Math.floor(sorted.length * 0.95)] ?? 0),
    worst: round(sorted[sorted.length - 1] ?? 0),
  })
  await back()

  // Ten chats opened one after another; the Mac reads the app's memory at this mark.
  for (const name of TEN) {
    await open(host, name)
    await sleep(150)
    await back()
  }
  mark('ten-chats', { chats: Object.keys(app.chats).length })
  await sleep(4000)
  await typing(host)
  mark('walk-done')
}

async function typing(host: Host): Promise<void> {
  // Typing: focus the composer (the keyboard comes up), then 64 characters go in one at a
  // time. Timed: the keyboard's arrival (focus to the last change of the visible height) and
  // the frames while the text goes in.
  await open(host, 'Ada')
  const input = document.querySelector<HTMLTextAreaElement>('[data-testid="composer"]')!
  const height = (): number => Math.round(Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--vvh')))
  const before = height()
  const focused = performance.now()
  let settled = focused
  const seen = new ResizeObserver(() => (settled = performance.now()))
  seen.observe(document.getElementById('app')!)
  input.focus()
  await sleep(1500)
  await frames('typing', async () => {
    for (const ch of 'The quick brown fox jumps over the lazy dog and keeps on typing.') {
      input.value += ch
      input.dispatchEvent(new Event('input', { bubbles: true }))
      await sleep(60)
    }
  })
  seen.disconnect()
  const box = input.getBoundingClientRect()
  mark('keyboard', {
    show_ms: Math.round(settled - focused),
    height_before: before,
    height_with_keyboard: height(),
    composer_bottom: Math.round(box.bottom),
    typed: input.value.length,
  })
}
