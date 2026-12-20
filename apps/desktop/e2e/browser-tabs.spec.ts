import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openMode, say } from './helpers'

test('browser tabs come back after a restart, and load when brought to the front', async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-tabs-'))
  const repo = join(tmp, 'harbor')
  execFileSync('git', ['init', '-q', '-b', 'main', repo])
  writeFileSync(join(repo, 'index.html'), '<!doctype html><title>Harbor demo</title><h1>Harbor is afloat</h1>')
  writeFileSync(join(repo, 'about.html'), '<!doctype html><title>About Harbor</title><h1>About this demo</h1>')
  writeFileSync(join(repo, 'crew.html'), '<!doctype html><title>The crew</title><h1>Who sails</h1>')

  let t = await launch()
  try {
    t.rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    const open = async (): Promise<void> => {
      await t.page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
      await openMode(t.page, 'browser')
    }
    await open()
    let address = t.page.getByTestId('browser-address')
    let tabs = t.page.getByTestId('browser-tab-item')
    for (const [i, file] of ['index.html', 'about.html', 'crew.html'].entries()) {
      if (i) await t.page.getByTestId('browser-new-tab').click()
      await address.fill(file)
      await address.press('Enter')
      await expect(address).toHaveValue(file)
    }
    await expect(tabs).toHaveText(['Harbor demo', 'About Harbor', 'The crew'])
    // The middle one is in front when the app goes away.
    await tabs.nth(1).click()
    await expect(address).toHaveValue('about.html')
    await expect.poll(() => t.page.evaluate(() => JSON.parse(localStorage.getItem('bosun.paneTabs') ?? '{}')).then((s) => Object.values(s as Record<string, { active: number }>)[0]?.active)).toBe(1)

    t = await t.restart()
    await open()
    address = t.page.getByTestId('browser-address')
    tabs = t.page.getByTestId('browser-tab-item')
    const lastReply = t.page.locator('[data-role="bot"]').last()
    // All three are back, in order, with their titles; the one in front has its page.
    await expect(tabs).toHaveText(['Harbor demo', 'About Harbor', 'The crew'])
    await expect(tabs.nth(1)).toHaveAttribute('aria-selected', 'true')
    await expect(address).toHaveValue('about.html')
    await say(t.page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('About this demo')
    // The others load when they come to the front, and the agent then reads them.
    await tabs.nth(2).click()
    await expect(address).toHaveValue('crew.html')
    await say(t.page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Who sails')
    await tabs.nth(0).click()
    await expect(address).toHaveValue('index.html')
    // Going back to one that is awake loads nothing again.
    await tabs.nth(2).click()
    await expect(address).toHaveValue('crew.html')

    // Closing the pane forgets its tabs.
    await t.page.getByTestId('browser-tab-close').first().click()
    await t.page.getByTestId('browser-tab-close').first().click()
    await expect(t.page.getByTestId('browser-tabs')).toHaveCount(0)
    await expect.poll(() => t.page.evaluate(() => localStorage.getItem('bosun.paneTabs'))).toBe('{}')
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
