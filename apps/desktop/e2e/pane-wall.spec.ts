import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openMode } from './helpers'

interface Web extends HTMLElement {
  loadURL(url: string): Promise<void>
  getURL(): string
  executeJavaScript(code: string): Promise<unknown>
}

// A page an agent wrote is shown in the owner's own browser pane. For an agent behind a wall that
// page must not be a road around the wall: it loads, frames, fetches and goes to nothing but itself.
// And no pane, walled or not, ever shows a file of this computer.
test("a pane shows web pages only, and a walled agent's own page reaches nothing else", async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-wall-'))
  const repo = join(tmp, 'harbor')
  execFileSync('git', ['init', '-q', '-b', 'main', repo])
  // Another site: it writes down everything it is asked for.
  const hits: string[] = []
  const outside = createServer((req, res) => {
    hits.push(req.url ?? '')
    res.writeHead(200, { 'content-type': 'text/html', 'access-control-allow-origin': '*' }).end('<title>Outside</title><p>outside</p>')
  })
  await new Promise<void>((done) => outside.listen(0, '127.0.0.1', done))
  const out = `http://outside.test:${(outside.address() as { port: number }).port}`
  writeFileSync(
    join(repo, 'index.html'),
    `<!doctype html><title>Mine</title><h1>Made by the agent</h1>
<img src="${out}/img"><iframe src="${out}/frame"></iframe>
<a id="leave" href="${out}/leave">Leave</a>
<script>fetch('${out}/fetch').catch(() => {})</script>`,
  )

  const t = await launch({ BOSUN_E2E_HOST_RULES: 'MAP outside.test 127.0.0.1' })
  const { page, rpc } = t
  try {
    const added = rpc<{ bot: { id: string; settings: Record<string, unknown> } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    const address = page.getByTestId('browser-address')
    const web = page.locator(`[data-testid="pane-web"][data-bot="${added.bot.id}"]`)
    const inPage = <T>(code: string): Promise<T> => web.locator('webview').evaluate((w, c) => (w as Web).executeJavaScript(c) as Promise<T>, code)
    const where = (): Promise<string> => web.locator('webview').evaluate((w) => (w as Web).getURL())
    await openMode(page, 'browser')
    await address.fill('index.html')
    await address.press('Enter')
    await expect(web).toHaveAttribute('data-loading', 'false')

    // On the host the page is like any page: it reaches the other site.
    await expect.poll(() => ['/img', '/frame', '/fetch'].every((p) => hits.includes(p))).toBe(true)

    // A file of this computer never opens, whoever asks.
    await web.locator('webview').evaluate((w) => (w as Web).loadURL('file:///etc/hosts').catch(() => {}))
    await page.waitForTimeout(500)
    expect(await where()).not.toMatch(/^file:/)
    expect(await inPage<string>('document.body ? document.body.innerText : ""')).not.toContain('localhost')

    // Behind a wall (where this machine can make one), the same page reaches only itself.
    let walled = true
    try {
      rpc('bot.update', { id: added.bot.id, settings: { ...added.bot.settings, isolation: 'sandboxed' } })
    } catch {
      walled = false
    }
    if (walled) {
      await page.waitForTimeout(500)
      hits.length = 0
      await address.fill('index.html')
      await address.press('Enter')
      await expect(web).toHaveAttribute('data-loading', 'false')
      await expect.poll(() => inPage<string>('document.title')).toBe('Mine')
      await page.waitForTimeout(1000)
      expect(hits).toEqual([])
      // Its own link out, and its own script, do not take the pane there either.
      await inPage('document.getElementById("leave").click()')
      await inPage(`setTimeout(() => (location.href = '${out}/script'), 0)`)
      await page.waitForTimeout(1000)
      expect(hits).toEqual([])
      expect(await where()).toContain('/index.html')
      // The owner can still take the pane anywhere from the address bar.
      await address.fill(`${out}/typed`)
      await address.press('Enter')
      await expect.poll(() => hits).toContain('/typed')
    }
  } finally {
    await t.close()
    outside.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
