import { expect, test } from '@playwright/test'
import { createServer } from 'node:http'
import { launch } from './helpers'

// The count of installs in use: once a day, four things, and a switch that says exactly which.
test('the install count sends four things once, and the switch turns it off', async () => {
  const got: { method: string; url: string; body: Record<string, unknown> }[] = []
  const site = createServer((req, res) => {
    let raw = ''
    req.on('data', (c) => (raw += c))
    req.on('end', () => {
      got.push({ method: req.method ?? '', url: req.url ?? '', body: JSON.parse(raw || '{}') as Record<string, unknown> })
      res.writeHead(204).end()
    })
  })
  await new Promise<void>((done) => site.listen(0, '127.0.0.1', done))
  const t = await launch({ BOSUN_USAGE_URL: `http://127.0.0.1:${(site.address() as { port: number }).port}/api/count` })
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await expect.poll(() => got.length, { timeout: 15_000 }).toBe(1)
    expect(got[0]!.method).toBe('POST')
    expect(Object.keys(got[0]!.body).sort()).toEqual(['arch', 'id', 'os', 'version'])
    expect(got[0]!.body.id).toMatch(/^[0-9a-f]{32}$/)

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    const row = page.locator('[data-setting="count-this-install"]')
    const id = String(got[0]!.body.id)
    await expect(row).toContainText(`a random id (${id.slice(0, 8)}…)`)
    await expect(row).toContainText(`the version (${String(got[0]!.body.version)})`)
    await expect(row).toContainText('Nothing else, and no address is kept.')
    await expect(row.getByTestId('usage-count')).toBeChecked()
    await row.getByTestId('usage-count').click()
    await expect(row).toContainText('Off: nothing is sent.')
    await expect(row).not.toContainText(id.slice(0, 8))
    expect(await page.evaluate(() => window.bosunShell.usage())).toMatchObject({ on: false, sends: { id: '' } })
    // Still once: the same day asked nothing more, and off asks nothing at all.
    expect(got).toHaveLength(1)
  } finally {
    await t.close()
    site.close()
  }
})

// A problem report is drafted here, read and edited by the owner, and only then opened on GitHub.
test('a problem report is drafted, edited and opened as a GitHub issue', async () => {
  const t = await launch()
  const { app, page, rpc } = t
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await page.getByTestId('report-problem').click()
    const dialog = page.getByTestId('report-dialog')
    const body = dialog.getByTestId('report-body')
    await expect(body).toHaveValue(/### Bosun\n- App: \d+\.\d+\.\d+/)
    await expect(body).toHaveValue(/### The end of the daemon log/)
    // Nothing of this test's home folder or the daemon's token is in the draft.
    const text = await body.inputValue()
    expect(text).not.toContain(t.home)
    await dialog.getByTestId('report-title').fill('The list is empty after a restart')
    await body.fill(`${text}\n\nMy own words.`)
    await dialog.getByTestId('report-open').click()
    await expect(dialog).toBeHidden()
    const opened = await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])
    const url = new URL(opened.at(-1)!)
    expect(url.origin + url.pathname).toBe('https://github.com/CyrisXD/bosun/issues/new')
    expect(url.searchParams.get('title')).toBe('The list is empty after a restart')
    expect(url.searchParams.get('body')).toContain('My own words.')
  } finally {
    await t.close()
  }
})
