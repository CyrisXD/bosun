import { expect, test } from '@playwright/test'
import { type ChildProcess, execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import jsQR from 'jsqr'
import { PNG } from 'pngjs'
import { ROOT, launch, say, shot } from './helpers'

const BIN = join(ROOT, 'target/debug')

/** A second daemon with its own home and port, as another machine would run. */
async function secondDaemon(name: string): Promise<{ home: string; rpc: <T>(m: string, p?: unknown) => T; link: () => string; stop: () => void }> {
  const dir = mkdtempSync(join(tmpdir(), 'bosun-e2e-host-'))
  const home = join(dir, 'home')
  const child: ChildProcess = spawn(join(BIN, 'bosund'), [], {
    stdio: 'ignore',
    env: {
      ...(process.env as Record<string, string>),
      BOSUN_HOME: home,
      BOSUN_PORT: '0',
      BOSUN_HOST_NAME: name,
      BOSUN_FAKE_HARNESS: join(BIN, 'bosun-fake-harness'),
      BOSUN_FAKE_STATE: join(dir, 'fake'),
      BOSUN_DEFAULT_HARNESS: 'fake',
      BOSUN_VAULT_KEY: 'file',
    },
  })
  for (let i = 0; i < 100 && !existsSync(join(home, 'daemon.json')); i++) await new Promise((r) => setTimeout(r, 100))
  const cli = (args: string[]) => execFileSync(join(BIN, 'bosun'), ['--home', home, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
  return {
    home,
    rpc: <T>(method: string, params: unknown = {}) => JSON.parse(cli(['rpc', method, JSON.stringify(params)])) as T,
    link: () => cli(['pair']).trim(),
    stop: () => {
      child.kill()
      rmSync(dir, { recursive: true, force: true })
    },
  }
}

test('a second host is added with a pairing link and both hosts chat', async () => {
  const t = await launch()
  const mini = await secondDaemon('Mini')
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    mini.rpc('bot.create', { name: 'Brook', colour: '#ffb86b', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await expect(page.getByTestId('host-row')).toHaveCount(1)

    // A link whose code is wrong is refused and nothing is added. So is a link from before
    // devices had their own tokens, with words that say what to do.
    const link = mini.link()
    await page.getByTestId('host-link').fill(link.replace(/code=.*/, `code=${'0'.repeat(64)}`))
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-error')).toContainText('refused')
    await page.getByTestId('host-link').fill(link.replace(/\?code=.*/, `#${'0'.repeat(64)}`))
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-error')).toContainText('older Bosun')
    await expect(page.getByTestId('host-row')).toHaveCount(1)

    // The real link adds the host. The link is never shown.
    await page.getByTestId('host-link').fill(link)
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-row')).toHaveCount(2)
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toContainText('Online')
    await expect(page.getByTestId('settings')).not.toContainText(link.split('code=')[1]!)
    // On the other host this app is a device of its own, online.
    const paired = mini.rpc<{ id: string; name: string; online: boolean }[]>('device.list')
    expect(paired.map((d) => [d.name, d.online])).toEqual([['Bosun on Studio', true]])
    // The link worked once: a second machine cannot use it.
    expect(() => execFileSync(join(BIN, 'bosun'), ['--home', join(t.home, 'cli'), '--link', link, 'status'], { stdio: 'pipe' })).toThrow(/expired or was already used/)
    await page.keyboard.press('Escape')

    // Bots from both hosts, each under its host's label.
    await expect(page.getByTestId('host-label')).toHaveCount(2)
    const studio = page.locator('section[data-host]').filter({ has: page.locator('[data-bot="Ada"]') })
    const other = page.locator('section[data-host]').filter({ has: page.locator('[data-bot="Brook"]') })
    await expect(studio.getByTestId('host-label')).toContainText(/studio/i)
    await expect(other.getByTestId('host-label')).toContainText(/mini/i)

    // Chat on each: the message lands on that host's daemon and nowhere else.
    await page.locator('[data-testid="bot-row"][data-bot="Brook"]').click()
    await say(page, '[[say:Hello from the mini.]]')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('Hello from the mini.')
    await shot(page, 'm9-hosts.png')
    await page.locator('[data-testid="bot-row"][data-bot="Ada"]').click()
    await say(page, '[[say:Hello from the studio.]]')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('Hello from the studio.')

    const texts = (list: { chat_id: string }[], call: <T>(m: string, p?: unknown) => T) =>
      JSON.stringify(list.map((b) => call('chat.messages', { chat_id: b.chat_id })))
    const onStudio = texts(rpc('bot.list'), rpc)
    const onMini = texts(mini.rpc('bot.list'), mini.rpc)
    expect(onStudio).toContain('Hello from the studio.')
    expect(onStudio).not.toContain('Hello from the mini.')
    expect(onMini).toContain('Hello from the mini.')
    expect(onMini).not.toContain('Hello from the studio.')

    // The host is remembered in the app's own folder, readable by the owner only.
    const saved = join(t.home, 'electron', 'hosts.json')
    expect(JSON.parse(readFileSync(saved, 'utf8'))).toHaveLength(1)
    expect(statSync(saved).mode & 0o777).toBe(0o600)

    // Revoked on the other host: this app's connection drops and it says why.
    mini.rpc('device.revoke', { id: paired[0]!.id })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toHaveAttribute('data-state', 'unauthorized')
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toContainText('Access was revoked there')
    expect(mini.rpc<unknown[]>('device.list')).toHaveLength(0)

    // Removing it takes its bots out of the list; the host itself is untouched.
    await page.getByRole('button', { name: 'Remove Mini' }).click()
    await expect(page.getByTestId('host-row')).toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(page.locator('[data-testid="bot-row"][data-bot="Brook"]')).toHaveCount(0)
    expect(JSON.parse(readFileSync(saved, 'utf8'))).toHaveLength(0)
    expect(mini.rpc<unknown[]>('bot.list')).toHaveLength(1)
  } finally {
    mini.stop()
    await t.close()
  }
})

/** One JSON-RPC call on a raw socket, as a phone app would make it. */
function ask(ws: WebSocket, id: number, method: string, params: unknown): Promise<{ result?: Record<string, unknown>; error?: { code: number; message: string } }> {
  return new Promise((resolve) => {
    const heard = (ev: MessageEvent): void => {
      const msg = JSON.parse(String(ev.data))
      if (msg.id !== id) return
      ws.removeEventListener('message', heard)
      resolve(msg)
    }
    ws.addEventListener('message', heard)
    ws.send(JSON.stringify({ jsonrpc: '2.0', id, method, params }))
  })
}
const opened = (url: string): Promise<WebSocket> =>
  new Promise((resolve, reject) => {
    const ws = new WebSocket(url)
    ws.addEventListener('open', () => resolve(ws))
    ws.addEventListener('error', () => reject(new Error('could not connect')))
  })

test('a device pairs with this Mac from the QR code, and revoking it drops its connection', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await expect(page.getByTestId('devices-empty')).toBeVisible()
    await page.getByTestId('pair-make').click()
    await expect(page.getByTestId('pair-expires')).toContainText('once, for the next 15 minutes')

    // Read the QR code as a camera would: from its pixels.
    const png = PNG.sync.read(await page.getByTestId('pair-qr').screenshot())
    const read = jsQR(new Uint8ClampedArray(png.data), png.width, png.height)
    expect(read?.data).toMatch(/^bosun:\/\/pair\/127\.0\.0\.1:\d+\?code=[0-9a-f]{64}$/)
    const [, authority, code] = /^bosun:\/\/pair\/(.+)\?code=(.+)$/.exec(read!.data)!

    // A phone pairs with the code and gets its own token.
    const phone = await opened(`ws://${authority}/rpc`)
    const closed = new Promise<void>((resolve) => phone.addEventListener('close', () => resolve()))
    const got = await ask(phone, 1, 'pair', { code, name: 'Mira\'s phone' })
    const token = String(got.result?.token)
    expect(token).toMatch(/^[0-9a-f]{64}$/)
    expect((await ask(phone, 2, 'host.info', {})).result?.name).toBe('Studio')
    const row = page.locator('[data-testid="device-row"][data-device="Mira\'s phone"]')
    await expect(row).toHaveAttribute('data-online', 'true')
    await expect(row.getByTestId('device-seen')).toHaveText('Online')
    await shot(page, 'm15-devices.png')

    // The code is spent.
    const second = await opened(`ws://${authority}/rpc`)
    expect((await ask(second, 1, 'pair', { code, name: 'Someone else' })).error?.message).toContain('expired or was already used')

    // Revoke asks first, then the phone's connection is closed by the host and its token is dead.
    await row.getByTestId('device-revoke').click()
    await expect(row.getByTestId('device-revoke')).toHaveText('Take its access away?')
    await row.getByTestId('device-revoke').click()
    await closed
    await expect(page.getByTestId('device-row')).toHaveCount(0)
    await expect(page.getByTestId('devices-empty')).toBeVisible()
    const back = await opened(`ws://${authority}/rpc`)
    expect((await ask(back, 1, 'auth', { token })).error?.message).toContain('revoked')
    expect(rpc<unknown[]>('device.list')).toHaveLength(0)
  } finally {
    await t.close()
  }
})
