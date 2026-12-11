import { expect, test } from '@playwright/test'
import { type ChildProcess, execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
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
    await expect(page.getByTestId('host-row')).toHaveCount(1)

    // A link whose token is wrong is refused and nothing is added.
    const link = mini.link()
    await page.getByTestId('host-link').fill(link.replace(/#.*/, `#${'0'.repeat(64)}`))
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-error')).toContainText('refused')
    await expect(page.getByTestId('host-row')).toHaveCount(1)

    // The real link adds the host. The link is never shown.
    await page.getByTestId('host-link').fill(link)
    await page.getByTestId('host-add').click()
    await expect(page.getByTestId('host-row')).toHaveCount(2)
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toContainText('Online')
    await expect(page.getByTestId('settings')).not.toContainText(link.split('#')[1]!)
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

    // Removing it takes its bots out of the list; the host itself is untouched.
    await page.getByTestId('open-settings').click()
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
