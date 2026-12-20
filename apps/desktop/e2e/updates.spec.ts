import { expect, test } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { launch } from './helpers'

// The app looks for a newer version of itself. A build that cannot install one by itself (the
// unsigned macOS build, a .deb) says so and points at the release page.
test('a newer version is announced, with the way to get it', async () => {
  // A stand-in update server: electron-updater's file, naming a version far ahead.
  const asked: string[] = []
  const feed = createServer((req, res) => {
    asked.push(req.url ?? '')
    if (!/^\/latest(-mac|-linux|-linux-arm64)?\.yml/.test(req.url ?? '')) return void res.writeHead(404).end()
    res.writeHead(200, { 'content-type': 'text/yaml' }).end(
      `version: 99.0.0\nfiles:\n  - url: Bosun-99.0.0.zip\n    sha512: AAAA\n    size: 1\npath: Bosun-99.0.0.zip\nsha512: AAAA\nreleaseDate: '2027-01-01T00:00:00.000Z'\n`,
    )
  })
  await new Promise<void>((done) => feed.listen(0, '127.0.0.1', done))
  const t = await launch({ BOSUN_UPDATE_URL: `http://127.0.0.1:${(feed.address() as { port: number }).port}`, BOSUN_UPDATE_SELF: '0' })
  const { app, page, rpc } = t
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    const notice = page.getByTestId('update-notice')
    await expect(notice).toContainText('Version 99.0.0 is out.', { timeout: 20_000 })
    await expect(notice).toHaveAttribute('data-kind', 'available')
    await notice.getByTestId('update-act').click()
    await expect.poll(() => app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])).toContain('https://github.com/CyrisXD/bosun/releases/tag/v99.0.0')

    // Settings › General says the same, beside this app's own version.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    const row = page.locator('[data-setting="version"]')
    await expect(row).toContainText('Version 99.0.0 is out.')
    await expect(row.getByTestId('app-version')).toContainText(/\d+\.\d+\.\d+/)
    await expect(row.getByTestId('update-download')).toBeVisible()
    expect(asked.some((u) => u.startsWith('/latest'))).toBe(true)
  } finally {
    await t.close()
    feed.close()
  }
})

// After an update the daemon from before still runs. With no agent at work the new one takes
// over by itself, once; if it is still the old one after that, the owner is told.
test('an older daemon gives way to the new one after an update', async () => {
  const t = await launch({ BOSUN_APP_VERSION: '99.0.0' })
  const { page, rpc, home } = t
  const pid = () => JSON.parse(readFileSync(join(home, 'home', 'daemon.json'), 'utf8')).pid as number
  try {
    const before = pid()
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await expect.poll(() => { try { return pid() } catch { return before } }, { timeout: 20_000 }).not.toBe(before)
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible({ timeout: 20_000 })
    const after = pid()
    // This test's daemon is the same build, so it is "older" still: said once, not swapped again.
    const notice = page.getByTestId('update-notice')
    await expect(notice).toHaveAttribute('data-kind', 'stale')
    await expect(notice).toContainText('Bosun was updated.')
    await page.waitForTimeout(3000)
    expect(pid()).toBe(after)
    // The owner's own restart asks first, then swaps it.
    await notice.getByTestId('update-act').click()
    await expect(notice).toContainText('Replies that are running will stop.')
    await notice.getByTestId('update-act').click()
    await expect.poll(() => { try { return pid() } catch { return after } }, { timeout: 20_000 }).not.toBe(after)
  } finally {
    await t.close()
  }
})
