import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import jsQR from 'jsqr'
import { PNG } from 'pngjs'
import { BIN, launch, say, secondDaemon, shot } from './helpers'

// These tests copy pairing links to the one system clipboard: one at a time, so none pastes another's.
test.describe.configure({ mode: 'default' })

test('a second host is added with a pairing link and both hosts chat', async () => {
  const t = await launch()
  const mini = await secondDaemon('Mini')
  const { app, page, rpc } = t
  /** What the owner copied on the other machine. */
  const copy = (text: string) => app.evaluate(({ clipboard }, text) => clipboard.writeText(text), text)
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    mini.rpc('bot.create', { name: 'Brook', colour: '#ffb86b', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await expect(page.getByTestId('host-row')).toHaveCount(1)

    // A link whose code is wrong is refused and nothing is added. So is a link from before
    // devices had their own tokens, with words that say what to do.
    // Nothing to type: the button takes the link the owner copied, and says so when there is none.
    const link = mini.link()
    await copy('some other text')
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-error')).toContainText('No pairing link is copied')
    await copy(link.replace(/code=.*/, `code=${'0'.repeat(64)}`))
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-error')).toContainText('refused')
    await copy(link.replace(/\?code=.*/, `#${'0'.repeat(64)}`))
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-error')).toContainText('older Bosun')
    await expect(page.getByTestId('host-row')).toHaveCount(1)

    // The real link adds the host. The link is never shown.
    await copy(link)
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-row')).toHaveCount(2)
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toContainText('Online')
    await expect(page.getByTestId('settings')).not.toContainText(link.split('code=')[1]!)
    // On the other host this app is a device of its own, online.
    // This computer's own Bosun pairs too, to look after Mini's bots: a device of its own there.
    const appDevices = () => mini.rpc<{ id: string; name: string; online: boolean }[]>('device.list').filter((d) => !d.name.startsWith('Main Bosun on'))
    const paired = appDevices()
    expect(paired.map((d) => [d.name, d.online])).toEqual([['Bosun on Studio', true]])
    // The link worked once: a second machine cannot use it.
    expect(() => execFileSync(join(BIN, 'bosun'), ['--home', join(t.home, 'cli'), '--link', link, 'status'], { stdio: 'pipe' })).toThrow(/expired or was already used/)
    await page.keyboard.press('Escape')

    // Each host's sections in the rail, under its name: this host's one section, the other's Bots.
    await expect(page.getByTestId('rail-host')).toHaveCount(2)
    await expect(page.getByTestId('rail-host').first()).toContainText(/studio/i)
    await expect(page.getByTestId('rail-host').last()).toContainText(/mini/i)
    const studioTile = page.locator('[data-testid="section-tile"][data-section="All"]')
    const miniTile = page.locator('[data-testid="section-tile"][data-section="Agents"]')
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()
    await miniTile.click()
    await expect(page.getByTestId('section-head')).toContainText(/mini/i)

    // Chat on each: the message lands on that host's daemon and nowhere else.
    await page.locator('[data-testid="bot-row"][data-bot="Brook"]').click()
    await say(page, '[[say:Hello from the mini.]]')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('Hello from the mini.')
    await shot(page, 'm9-hosts.png')
    await studioTile.click()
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
    expect(appDevices()).toHaveLength(0)

    // Removing it takes its bots out of the list; the host itself is untouched.
    await page.getByRole('button', { name: 'Remove Mini' }).click()
    await expect(page.getByTestId('remove-host-way')).toHaveCount(0)
    await page.getByTestId('remove-host-confirm').click()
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

/** Stand-in `tailscale`, `route` and `ipconfig`: Tailscale is on, at `::1` (an address a test can
 * listen on), and the local network is 10.255.255.254. */
function netFakes(): string {
  const dir = mkdtempSync(join(tmpdir(), 'bosun-e2e-net-'))
  const put = (name: string, body: string) => {
    writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`)
    chmodSync(join(dir, name), 0o755)
  }
  mkdirSync(dir, { recursive: true })
  put('tailscale', `echo '{"BackendState":"Running","Self":{"DNSName":"","TailscaleIPs":["::1"]}}'`)
  put('route', `echo '  interface: en9'`)
  put('ipconfig', 'echo 10.255.255.254')
  return dir
}

test('a device pairs with this computer from the QR code, and revoking it drops its connection', async () => {
  const net = netFakes()
  const t = await launch({ BOSUN_NET_BIN: net })
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="devices"]').click()
    await expect(page.getByTestId('devices-empty')).toBeVisible()

    // Choices, not a text box: Tailscale is picked first since the phone app can use it.
    await expect(page.getByTestId('hosts').locator('input:not([type="checkbox"])')).toHaveCount(0)
    // Shells from paired devices are off until the owner turns them on here.
    const shells = page.getByTestId('device-shells')
    await expect(shells).not.toBeChecked()
    await shells.click()
    await expect.poll(() => rpc<{ device_shells: boolean }>('settings.get').device_shells).toBe(true)
    await shells.click()
    await expect.poll(() => rpc<{ device_shells: boolean }>('settings.get').device_shells).toBe(false)
    const options = page.getByTestId('pair-option')
    await expect(options).toHaveCount(2)
    await expect(options.nth(0)).toHaveAttribute('data-kind', 'tailscale')
    await expect(options.nth(0)).toHaveAttribute('aria-checked', 'true')
    await expect(options.nth(0)).toContainText('Phone app')
    await expect(options.nth(1)).toContainText('10.255.255.254')
    await expect(options.nth(1)).toContainText('The phone app needs Tailscale')
    await expect(page.getByTestId('pair-listening')).toHaveCount(0)
    await shot(page, 'pair-options.png')

    // One click: this computer listens there, and the code shows.
    await page.getByTestId('pair-make').click()
    await expect(page.getByTestId('pair-expires')).toContainText('once, for the next 15 minutes')
    await expect(page.getByTestId('pair-listening')).toContainText('[::1]')
    await expect(options.nth(0).getByTestId('pair-option-listening')).toBeVisible()
    await shot(page, 'pair-code.png')

    // Read the QR code as a camera would: from its pixels.
    const png = PNG.sync.read(await page.getByTestId('pair-qr').screenshot())
    const read = jsQR(new Uint8ClampedArray(png.data), png.width, png.height)
    expect(read?.data).toMatch(/^bosun:\/\/pair\/\[::1\]:\d+\?code=[0-9a-f]{64}$/)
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

    // Stop: nothing listens there any more.
    await page.getByTestId('pair-stop').click()
    await expect(page.getByTestId('pair-listening')).toHaveCount(0)
    await expect(page.getByTestId('pair-card')).toHaveCount(0)
    await expect(opened(`ws://${authority}/rpc`)).rejects.toThrow('could not connect')
  } finally {
    await t.close()
    rmSync(net, { recursive: true, force: true })
  }
})

// One Bosun across servers: a server added to the app is linked to this computer's daemon, its own main
// bot leaves the list, and this computer's main bot makes a bot there. Removing the server unlinks it.
test('this computer’s main agent looks after a server the app adds', async () => {
  const t = await launch()
  const mini = await secondDaemon('Mini')
  const { app, page, rpc } = t
  const copy = (text: string) => app.evaluate(({ clipboard }, text) => clipboard.writeText(text), text)
  try {
    rpc('bot.create', { name: 'Bosun', colour: '#44e3ff', kind: 'main' })
    mini.rpc('bot.create', { name: 'Bosun', colour: '#44e3ff', kind: 'main' })

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await copy(mini.link())
    await page.getByTestId('host-add').click()
    const row = page.locator('[data-testid="host-row"][data-host="Mini"]')
    await expect(row.getByTestId('host-managed')).toHaveText('Managed here')
    expect(rpc<{ name: string }[]>('peer.list').map((p) => p.name)).toEqual(['Mini'])
    expect(mini.rpc<{ name: string }[]>('device.list').some((d) => d.name.startsWith('Main Bosun on'))).toBe(true)
    await page.keyboard.press('Escape')

    // One Bosun in the list, though both machines have one.
    await expect(page.getByTestId('main-row')).toHaveCount(1)
    await page.getByTestId('main-row').click()
    await say(page, '[[show:bot_create {"server":"Mini","name":"Scout","kind":"personal"}]]')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('On Mini: Created the agent Scout')
    await expect.poll(() => mini.rpc<{ name: string }[]>('bot.list').some((b) => b.name === 'Scout')).toBe(true)
    expect(rpc<{ name: string }[]>('bot.list').some((b) => b.name === 'Scout')).toBe(false)

    // Removing the server from the app unlinks it, and gives up the access there.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await page.getByRole('button', { name: 'Remove Mini' }).click()
    await page.getByTestId('remove-host-confirm').click()
    await expect(page.getByTestId('host-row')).toHaveCount(1)
    await expect.poll(() => rpc<unknown[]>('peer.list').length).toBe(0)
    await expect.poll(() => mini.rpc<{ name: string }[]>('device.list').some((d) => d.name.startsWith('Main Bosun on'))).toBe(false)
  } finally {
    mini.stop()
    await t.close()
  }
})
