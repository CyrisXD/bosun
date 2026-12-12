import { type Locator, type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, shot } from './helpers'

/** The same screen in both themes. */
async function themed(page: Page, name: string): Promise<void> {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
    // Colours and the open tab's bar ease over 150 ms.
    await page.waitForTimeout(300)
    await shot(page, `${name}-${theme}.png`)
  }
  await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
}

/** Whether a tab of the strip is wholly inside the strip's visible part. */
async function inView(strip: Locator, tab: Locator): Promise<boolean> {
  const a = (await strip.boundingBox())!
  const b = (await tab.boundingBox())!
  return b.x >= a.x - 0.5 && b.x + b.width <= a.x + a.width + 0.5
}

test('settings: the section strip of a narrow panel, the list of a wide one, and the pages', async () => {
  test.setTimeout(90_000)
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-settings-')))
  execFileSync('git', ['init', '-q', '-b', 'main'], { cwd: repo })
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('skill.write', { bot_id: atlas.id, name: 'deploy.md', text: '# Deploy\n\nShip a release: tag, build, upload, announce.\n' })
    rpc('skill.write', { bot_id: atlas.id, name: 'triage.md', text: '# Triage\n\nSort new issues by how much they hurt.\n' })
    rpc('skill.set', { bot_id: atlas.id, name: 'triage.md', enabled: false })
    rpc('vault.add', { kind: 'api_key', name: 'Echo key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })

    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await page.getByTestId('tab-settings').click()
    const strip = page.getByTestId('settings-picker')

    // Narrow: a strip of tabs, not a dropdown. It scrolls sideways and keeps the open tab in view.
    await expect(strip).toBeVisible()
    await expect(page.getByTestId('settings-nav')).toBeHidden()
    expect(await strip.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true)
    await openSection(page, 'skills')
    await expect(strip.locator('[aria-current="page"]')).toHaveAttribute('data-section', 'skills')
    await expect(page.locator('[data-testid="skill"]')).toHaveCount(2)
    await expect(page.locator('[data-testid="skill"][data-name="triage.md"] [data-testid="skill-toggle"]')).not.toBeChecked()
    await themed(page, 'settings-narrow-skills')
    await openSection(page, 'danger')
    await expect.poll(() => inView(strip, strip.locator('[data-section="danger"]'))).toBe(true)
    // Arrow keys step through the tabs, as in any tab strip.
    await strip.locator('[data-section="danger"]').focus()
    await page.keyboard.press('ArrowLeft')
    await expect(strip.locator('[aria-current="page"]')).toHaveAttribute('data-section', 'budget')
    await expect(strip.locator('[data-section="budget"]')).toBeFocused()
    await openSection(page, 'profile')
    await expect.poll(() => inView(strip, strip.locator('[data-section="profile"]'))).toBe(true)
    await themed(page, 'settings-narrow-profile')
    await openSection(page, 'approvals')
    await themed(page, 'settings-narrow-approvals')

    // Wide: the same sections as a list beside the page, with icons and a title over the page.
    const resize = page.getByTestId('panel-resize')
    for (let i = 0; i < 12; i++) await resize.press('ArrowLeft')
    await expect(strip).toBeHidden()
    await expect(page.getByTestId('settings-nav')).toBeVisible()
    await openSection(page, 'skills')
    await expect(page.getByTestId('settings-title')).toHaveText('Skills and tools')
    await themed(page, 'settings-wide-skills')
    await openSection(page, 'agent')
    await themed(page, 'settings-wide-agent')
    await openSection(page, 'memory')
    await themed(page, 'settings-wide-memory')

    // A project: the project first, then its manager.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openSection(page, 'project')
    await expect(page.getByTestId('project-settings')).toBeVisible()
    await themed(page, 'settings-project')

    // The app's own Settings: one title per page, the same rows and switches.
    await page.getByTestId('open-settings').click()
    await expect(page.getByTestId('app-settings-title')).toHaveText('General')
    await expect(page.getByTestId('show-tools')).toHaveClass(/switch/)
    await themed(page, 'settings-app-general')
    for (const tab of ['hosts', 'vault', 'accounts']) {
      await page.locator(`[data-settings-tab="${tab}"]`).click()
      await expect(page.getByTestId('settings')).toHaveAttribute('data-tab', tab)
      await themed(page, `settings-app-${tab}`)
    }
  } finally {
    await t.close()
    rmSync(repo, { recursive: true, force: true })
  }
})

test('settings: signing in to a second Claude account takes one click', async () => {
  test.setTimeout(60_000)
  const own = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-own-')))
  const fake = join(import.meta.dirname, '../../../target/debug/bosun-fake-harness')
  const t = await launch({
    BOSUN_CLAUDE: fake,
    // The owner's own setup, never the real one.
    CLAUDE_CONFIG_DIR: join(own, 'claude'),
    CODEX_HOME: join(own, 'codex'),
    // The fake "browser" finishes the sign-in after a moment.
    FAKE_SIGNIN_WAIT_MS: '2500',
  })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="accounts"]').click()
    await page.getByTestId('account-signin-claude').click()
    const row = page.getByTestId('account-signin')
    await expect(row).toHaveAttribute('data-state', 'waiting')
    await expect(row).toContainText('Finish signing in in your browser.')
    await expect(page.getByTestId('account-signin-copy')).toBeVisible()
    await themed(page, 'accounts-signin-waiting')
    await expect(row).toHaveAttribute('data-state', 'done', { timeout: 15_000 })
    await expect(page.getByTestId('account-signin-result')).toContainText('Added second@example.com (Max)')
    const account = page.getByTestId('account-row')
    await expect(account).toHaveCount(1)
    await expect(account).toContainText('second@example.com (Max)')
    await expect(account).toContainText('Claude Code · Max plan')
    await themed(page, 'accounts-signin-done')
    await page.getByTestId('account-signin-dismiss').click()
    await expect(row).toHaveCount(0)
  } finally {
    await t.close()
    rmSync(own, { recursive: true, force: true })
  }
})
