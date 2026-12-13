import { type Page, expect, test } from '@playwright/test'
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, shot } from './helpers'

const FAKE = join(import.meta.dirname, '../../../target/debug/bosun-fake-harness')

/** The same screen in both themes. */
async function themed(page: Page, name: string): Promise<void> {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
    await page.waitForTimeout(200)
    await shot(page, `${name}-${theme}.png`)
  }
  await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
}

test('agents: each agent says where it stands, and a sign-in is added and put in use in one click each', async () => {
  test.setTimeout(60_000)
  const own = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-own-')))
  // The owner is already signed in to Claude Code outside Bosun.
  mkdirSync(join(own, 'claude'), { recursive: true })
  writeFileSync(join(own, 'claude/.fake-login'), 'owner@example.com\nmax\n')
  const t = await launch({
    BOSUN_CLAUDE: FAKE,
    // Pi is not installed here.
    BOSUN_PI: join(own, 'bin/pi'),
    // The owner's own setup, never the real one.
    CLAUDE_CONFIG_DIR: join(own, 'claude'),
    CODEX_HOME: join(own, 'codex'),
    // The fake "browser" finishes the sign-in after a moment.
    FAKE_SIGNIN_WAIT_MS: '2500',
  })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 900))
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="agents"]').click()
    await expect(page.getByTestId('app-settings-title')).toHaveText('Agents')

    // One card per agent, with where it stands and the one next step.
    const card = (h: string) => page.locator(`[data-testid="agent-card"][data-harness="${h}"]`)
    await expect(card('claude')).toHaveAttribute('data-state', 'ready')
    await expect(card('claude').getByTestId('agent-state')).toHaveText('Installed 9.9.9 · signed in as owner@example.com · Max')
    await expect(card('claude').getByTestId('agent-next')).toHaveCount(0)
    await expect(card('codex')).toHaveAttribute('data-state', 'signin')
    await expect(card('codex').getByTestId('agent-next')).toHaveText('Sign in')
    await expect(card('pi')).toHaveAttribute('data-state', 'missing')
    await expect(card('pi').getByTestId('agent-state')).toHaveText('Not installed')
    await expect(card('pi').getByTestId('agent-next')).toHaveText('Install')

    // The owner's own sign-in is the system default, in use.
    const own0 = card('claude').locator('[data-testid="agent-signin"][data-id=""]')
    await expect(own0).toContainText('System default')
    await expect(own0).toContainText('owner@example.com')
    await expect(own0.getByTestId('agent-signin-in-use')).toBeVisible()
    await themed(page, 'agents')

    // Another sign-in: the agent's own login, followed here.
    await card('claude').getByTestId('agent-signin-add').click()
    const job = page.getByTestId('agent-signin-job')
    await expect(job).toHaveAttribute('data-state', 'waiting')
    await expect(job).toContainText('Finish signing in to Claude Code in your browser.')
    await expect(page.getByTestId('agent-signin-copy')).toBeVisible()
    await themed(page, 'agents-signin-waiting')
    await expect(job).toHaveAttribute('data-state', 'done', { timeout: 15_000 })
    await expect(page.getByTestId('agent-signin-result')).toContainText('Added second@example.com')
    const second = card('claude').locator('[data-testid="agent-signin"]', { hasText: 'second@example.com' })
    await expect(second).toHaveAttribute('data-in-use', 'false')

    // Put it in use: every bot on Claude Code now runs on it.
    await second.getByTestId('agent-signin-use').click()
    await expect(second).toHaveAttribute('data-in-use', 'true')
    await expect(own0).toHaveAttribute('data-in-use', 'false')
    await expect(card('claude').getByTestId('agent-state')).toContainText('signed in as second@example.com')
    await page.getByTestId('agent-signin-dismiss').click()
    await expect(job).toHaveCount(0)
    await themed(page, 'agents-two-signins')
  } finally {
    await t.close()
    rmSync(own, { recursive: true, force: true })
  }
})

test('agents: a missing agent installs with one click', async () => {
  test.setTimeout(60_000)
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-install-')))
  const pi = join(dir, 'bin/pi')
  // An installer stand-in: it puts a Pi where the daemon looks, after a moment.
  const installer = join(dir, 'installer')
  writeFileSync(installer, `#!/bin/sh\necho "added 1 package"\nsleep 1\nmkdir -p "${join(dir, 'bin')}"\ncp "${FAKE}" "${pi}"\necho done\n`)
  chmodSync(installer, 0o755)
  const t = await launch({ BOSUN_PI: pi, BOSUN_AGENT_INSTALLER: installer })
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="agents"]').click()
    const card = page.locator('[data-testid="agent-card"][data-harness="pi"]')
    await expect(card).toHaveAttribute('data-state', 'missing')
    await card.getByTestId('agent-next').click()
    await expect(card.getByTestId('agent-job')).toContainText('Installing…')
    await shot(page, 'agents-installing.png')
    await expect(card).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
    await expect(card.getByTestId('agent-state')).toContainText('Installed 9.9.9')
    await expect(card.getByTestId('agent-next')).toHaveCount(0)
    await shot(page, 'agents-installed.png')
  } finally {
    await t.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
