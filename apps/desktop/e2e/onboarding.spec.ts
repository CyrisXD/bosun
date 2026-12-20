import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, themedShot } from './helpers'

const BIN = join(import.meta.dirname, '../../../target/debug')
const FAKE = join(BIN, 'bosun-fake-harness')
/** A run that is a trial from its start: the first run is not skipped, and the helper leaves the
 * owner's daemon (which never starts) alone. */
const FIRST = { BOSUN_FIRST_RUN: '', BOSUN_E2E_SECTIONS: 'default' }

interface Bot {
  name: string
  kind: string
  harness: string
  model?: string | null
  source?: string | null
  settings: { isolation: string }
}

test('first run as a trial: Claude Code is installed and signed in from the steps, then the main agent starts in a sandbox', async () => {
  test.setTimeout(120_000)
  // As `pnpm dev:fresh`: the whole run is a trial, on a daemon with an empty home of its own.
  const t = await launch({ ...FIRST, BOSUN_FRESH: 'missing' })
  const { page, home } = t
  const trial = <T>(method: string): T => JSON.parse(execFileSync(join(BIN, 'bosun'), ['--home', join(home, 'home/trial'), 'rpc', method, '{}'], { encoding: 'utf8' })) as T
  try {
    await expect(page.getByTestId('trial-bar')).toContainText('Nothing here touches your own setup')
    // 1: what Bosun is.
    const run = page.getByTestId('first-run')
    await expect(run).toHaveAttribute('data-step', '1')
    await expect(run).toContainText('Welcome to Bosun')
    for (const word of ['Agents.', 'Projects.', 'Bosun, the main agent.']) await expect(run).toContainText(word)
    await themedShot(page, 'first-run-welcome')
    await page.getByTestId('first-run-next').click()

    // 2: Claude Code is not here. One button installs it, the next signs in; only then can it go on.
    await expect(run).toHaveAttribute('data-step', '2')
    await expect(page.locator('[data-testid="first-run-route-card"][data-route="claude"]')).toHaveAttribute('data-picked', 'true')
    const step = page.getByTestId('agent-step')
    await expect(step).toHaveAttribute('data-state', 'missing')
    await expect(page.getByTestId('first-run-next')).toBeDisabled()
    await themedShot(page, 'first-run-missing')
    await expect(page.getByTestId('agent-step-next')).toHaveText('Install')
    await page.getByTestId('agent-step-next').click()
    await expect(page.getByTestId('agent-step-job')).toContainText('Installing…')
    await expect(step).toHaveAttribute('data-state', 'signin', { timeout: 20_000 })
    await expect(page.getByTestId('agent-step-state')).toContainText('not signed in')
    await expect(page.getByTestId('first-run-next')).toBeDisabled()
    await themedShot(page, 'first-run-signed-out')
    await expect(page.getByTestId('agent-step-next')).toHaveText('Sign in')
    await page.getByTestId('agent-step-next').click()
    await expect(page.getByTestId('agent-step-signin')).toContainText('Finish signing in to Claude Code in your browser.')
    await expect(step).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
    await expect(page.getByTestId('agent-step-state')).toContainText('signed in as')
    await themedShot(page, 'first-run-ready')
    await page.getByTestId('first-run-next').click()

    // 3: the main agent is the suggestion.
    await expect(run).toHaveAttribute('data-step', '3')
    await expect(page.getByTestId('first-run-main')).toHaveAttribute('aria-checked', 'true')
    await themedShot(page, 'first-run-agent')
    await page.getByTestId('first-run-next').click()

    // 4: this computer is the default; a level this machine cannot run says why and cannot be picked.
    await expect(run).toHaveAttribute('data-step', '4')
    const level = (l: string) => page.locator(`[data-testid="first-run-level"][data-level="${l}"]`)
    await expect(level('host')).toHaveAttribute('aria-checked', 'true')
    await expect(level('vm')).toHaveAttribute('aria-disabled', 'true')
    await expect(level('vm').getByTestId('first-run-level-why')).toBeVisible()
    await level('vm').click({ force: true })
    await expect(level('host')).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByTestId('first-run-server')).toContainText('Settings, Machines')
    // Back keeps what was picked.
    await page.getByTestId('first-run-back').click()
    await expect(page.getByTestId('first-run-main')).toHaveAttribute('aria-checked', 'true')
    await page.getByTestId('first-run-next').click()
    const sandbox = process.platform === 'darwin' || (await level('sandboxed').getAttribute('aria-disabled')) !== 'true'
    if (sandbox) await level('sandboxed').click()
    await themedShot(page, 'first-run-where')
    await expect(page.getByTestId('first-run-next')).toHaveText('Start with Bosun')
    await page.getByTestId('first-run-next').click()

    // The main agent is made on Claude Code, walled from its first turn, and says hello.
    await expect(page.getByTestId('chat')).toBeVisible()
    await expect(run).toHaveCount(0)
    const bots = trial<Bot[]>('bot.list')
    expect(bots).toHaveLength(1)
    expect(bots[0]).toMatchObject({ name: 'Bosun', kind: 'main', harness: 'claude', settings: { isolation: sandbox ? 'sandboxed' : '' } })
    await expect(page.getByTestId('agent-fix')).toHaveCount(0)
    await expect(page.locator('[data-role="bot"]').first()).toBeVisible({ timeout: 30_000 })
    await expect(page.getByTestId('trial-bar')).toBeVisible()
  } finally {
    await t.close()
  }
})

test('first run from Settings: a trial starts beside the owner’s data and leaves it as it was', async () => {
  test.setTimeout(120_000)
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Mine', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Mine"]')).toBeVisible()
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await page.getByTestId('trial-agent').selectOption('signin')
    await Promise.all([page.waitForEvent('load'), page.getByTestId('trial-start').click()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })

    // A fresh Bosun: none of the owner's agents, the first run from its start, signed out.
    await expect(page.getByTestId('trial-bar')).toHaveAttribute('data-agent', 'signin')
    await expect(page.getByTestId('first-run')).toHaveAttribute('data-step', '1')
    await expect(page.locator('[data-testid="bot-row"]')).toHaveCount(0)
    await page.getByTestId('first-run-next').click()
    await expect(page.getByTestId('agent-step')).toHaveAttribute('data-state', 'signin')
    await expect(page.getByTestId('agent-step-next')).toHaveText('Sign in')
    // The other ways in are there; in a trial nothing is signed in to for real.
    await page.locator('[data-testid="first-run-route-card"][data-route="openrouter"]').getByRole('radio').click()
    await page.getByTestId('model-source-openrouter').click()
    await expect(page.getByTestId('first-run-setup')).toContainText('This is a trial, so nothing is signed in to')
    await expect(page.getByTestId('first-run-next')).toBeDisabled()

    // Skipping leaves for the plain empty screen, which leads back.
    await page.getByTestId('first-run-skip').click()
    await expect(page.getByTestId('empty')).toContainText('No agents yet')
    await page.getByTestId('empty-guide').click()
    await expect(page.getByTestId('first-run')).toHaveAttribute('data-step', '1')

    // Leaving: the owner's own Bosun is back, untouched, and the first run does not show there.
    await Promise.all([page.waitForEvent('load'), page.getByTestId('trial-leave').click()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })
    await expect(page.getByTestId('trial-bar')).toHaveCount(0)
    await expect(page.locator('[data-testid="bot-row"][data-bot="Mine"]')).toBeVisible()
    expect(rpc<Bot[]>('bot.list').map((b) => b.name)).toEqual(['Mine'])
  } finally {
    await t.close()
  }
})

test('first run for real: a project on OpenRouter, with the model picked; then the chat says when its agent is not ready', async () => {
  test.setTimeout(120_000)
  // A stand-in OpenRouter that swaps any code for a key.
  const router = createServer((req, res) => {
    let body = ''
    req.on('data', (c) => (body += c))
    req.on('end', () => {
      if (req.url === '/api/v1/auth/keys' && req.method === 'POST') return void res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ key: 'sk-or-v1-e2e' }))
      res.writeHead(404).end()
    })
  })
  await new Promise<void>((done) => router.listen(0, '127.0.0.1', done))
  const base = `http://127.0.0.1:${(router.address() as AddressInfo).port}`
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-first-')))
  const repo = join(dir, 'shop')
  mkdirSync(repo)
  // Claude Code is not installed; the installer stand-in puts it there after a moment.
  const claude = join(dir, 'bin/claude')
  const installer = join(dir, 'installer')
  writeFileSync(installer, `#!/bin/sh\necho "added 1 package"\nsleep 1\nmkdir -p "${join(dir, 'bin')}"\ncp "${FAKE}" "${claude}"\n`)
  chmodSync(installer, 0o755)
  const t = await launch({ BOSUN_FIRST_RUN: '', BOSUN_CLAUDE: claude, BOSUN_PI: join(dir, 'bin/pi'), BOSUN_CODEX: join(dir, 'bin/codex'), BOSUN_AGENT_INSTALLER: installer, BOSUN_OPENROUTER_URL: base, CLAUDE_CONFIG_DIR: join(dir, 'claude'), FAKE_SIGNIN_WAIT_MS: '1500' })
  const { page, rpc, app } = t
  try {
    await page.getByTestId('first-run-next').click()
    await page.locator('[data-testid="first-run-route-card"][data-route="openrouter"]').getByRole('radio').click()

    // Nothing here runs models yet: the program comes first (no Claude account needed for it).
    const setup = page.getByTestId('first-run-setup')
    await expect(setup).toContainText('First, the program that runs the models')
    await page.getByTestId('agent-step-next').click()
    await expect(page.getByTestId('model-source-openrouter')).toBeVisible({ timeout: 20_000 })
    await expect(page.getByTestId('first-run-next')).toBeDisabled()
    await themedShot(page, 'first-run-openrouter')

    // Then OpenRouter's own sign-in, as in Settings.
    await page.getByTestId('model-source-openrouter').click()
    await expect(page.getByTestId('openrouter-signin')).toHaveAttribute('data-state', 'waiting')
    const opened = await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])
    const url = new URL(opened.at(-1)!)
    const back = new URL(url.searchParams.get('callback_url')!)
    back.hostname = '127.0.0.1'
    back.searchParams.set('code', 'any-code')
    back.searchParams.set('state', url.searchParams.get('state')!)
    expect(await (await fetch(back)).text()).toContain('Signed in to OpenRouter')
    await expect(page.getByTestId('first-run-source-ready')).toContainText('OpenRouter is ready')
    await page.getByTestId('first-run-next').click()

    // A project: its folder is looked at as it is typed, and the model is asked for.
    await page.getByTestId('first-run-project').click()
    await expect(page.getByTestId('first-run-next')).toBeDisabled()
    await page.getByTestId('first-run-path').fill(join(dir, 'nowhere'))
    await expect(page.getByTestId('first-run-folder-note')).toHaveText('There is no folder there.')
    await page.getByTestId('first-run-path').fill(repo)
    await expect(page.getByTestId('first-run-folder-note')).toContainText('not a git repo yet. Bosun starts one there.')
    const model = page.getByTestId('first-run-model')
    await model.fill('acme/quick-1')
    await model.press('Enter')
    await themedShot(page, 'first-run-project')
    await page.getByTestId('first-run-next').click()
    await expect(page.getByTestId('first-run-next')).toHaveText('Add the project')
    await page.getByTestId('first-run-next').click()

    // The project is there, on OpenRouter, with its manager's chat open. Claude Code is signed out,
    // which does not matter to an agent that runs on OpenRouter: no card.
    await expect(page.getByTestId('chat')).toBeVisible()
    const source = rpc<{ id: string; provider: string }[]>('account.list').find((a) => a.provider === 'openrouter')!
    const made = rpc<Bot[]>('bot.list')
    expect(made).toHaveLength(1)
    expect(made[0]).toMatchObject({ name: 'shop', kind: 'project', harness: 'claude', model: 'acme/quick-1', source: source.id })
    await expect(page.getByTestId('agent-fix')).toHaveCount(0)

    // An agent on Claude Code's own sign-in cannot answer yet: its chat says so, with the step.
    rpc('bot.create', { name: 'Atlas', colour: '#ffb454', kind: 'personal', harness: 'claude' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    const fix = page.getByTestId('agent-fix')
    await expect(fix).toHaveAttribute('data-state', 'signin')
    await expect(fix).toContainText('Claude Code is not signed in. Atlas cannot answer until it is.')
    await themedShot(page, 'chat-agent-not-ready')
    await fix.getByTestId('agent-step-next').click()
    await expect(fix).toHaveCount(0, { timeout: 20_000 })
  } finally {
    await t.close()
    router.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
