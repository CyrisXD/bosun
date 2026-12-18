import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { type IncomingMessage, createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openMode, shot } from './helpers'

// A site that picks its layout by the device that asks, as many do: its phone page for a phone,
// a desktop page 1100 px wide (that does not fit a narrow pane) for anything else.
const phoneAsks = (req: IncomingMessage): boolean =>
  / Mobile Safari\//.test(req.headers['user-agent'] ?? '') && req.headers['sec-ch-ua-mobile'] === '?1'

test('the browser pane is a phone to sites when narrow, and a desktop when wide', async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-device-'))
  const repo = join(tmp, 'harbor')
  execFileSync('git', ['init', '-q', '-b', 'main', repo])
  // A page on this machine that does not fit a narrow pane either: it is never loaded again by itself.
  writeFileSync(join(repo, 'wide.html'), '<!doctype html><title>Wide file</title><div style="width:1100px">wide</div><script>sessionStorage.n=(+sessionStorage.n||0)+1;document.title="Wide file "+sessionStorage.n</script>')
  const site = createServer((req, res) => {
    res.setHeader('content-type', 'text/html')
    res.setHeader('accept-ch', 'Sec-CH-UA-Mobile, Sec-CH-UA-Platform')
    res.end(
      phoneAsks(req)
        ? '<!doctype html><meta name="viewport" content="width=device-width"><title>Shop for phones</title><h1>Phone shop</h1>'
        : '<!doctype html><title>Shop for desktops</title><div style="width:1100px"><h1>Desktop shop</h1></div>',
    )
  })
  await new Promise<void>((done) => site.listen(0, '127.0.0.1', done))
  const port = (site.address() as { port: number }).port

  const t = await launch({ BOSUN_E2E_HOST_RULES: 'MAP shop.test 127.0.0.1' })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1440, 900))
    const added = rpc<{ bot: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openMode(page, 'browser')
    const address = page.getByTestId('browser-address')
    const web = page.locator(`[data-testid="pane-web"][data-bot="${added.bot.id}"]`)
    const view = web.locator('webview')
    const title = (): Promise<string> => view.evaluate((w) => (w as unknown as { getTitle(): string }).getTitle())
    const drag = async (dx: number): Promise<void> => {
      const box = (await page.getByTestId('panel-resize').boundingBox())!
      const [x, y] = [box.x + box.width / 2, box.y + 200]
      await page.mouse.move(x, y)
      await page.mouse.down()
      await page.mouse.move(x + dx / 2, y)
      await page.mouse.move(x + dx, y)
      await page.mouse.up()
    }

    // 420 px: a phone. The site sends its phone page.
    await address.fill(`http://shop.test:${port}/`)
    await address.press('Enter')
    await expect(view).toHaveAttribute('data-device', 'phone')
    await expect.poll(title).toBe('Shop for phones')
    await shot(page, 'browser-phone.png')

    // Wider than 640: a desktop again, and the phone page loads again as the desktop one.
    await drag(-400)
    await expect(view).toHaveAttribute('data-device', 'desktop')
    await expect.poll(title).toBe('Shop for desktops')

    // Narrow again: the desktop page scrolls sideways, so it loads again as the phone page.
    await drag(400)
    await expect(view).toHaveAttribute('data-device', 'phone')
    await expect.poll(title).toBe('Shop for phones')

    // A page on this machine is left as it is, however it fits: its state is not lost.
    await drag(-400)
    await address.fill('wide.html')
    await address.press('Enter')
    await expect.poll(title).toBe('Wide file 1')
    await drag(400)
    await expect(view).toHaveAttribute('data-device', 'phone')
    await page.waitForTimeout(800)
    expect(await title()).toBe('Wide file 1')
  } finally {
    await t.close()
    site.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
