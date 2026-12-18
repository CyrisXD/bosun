import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer as httpServer } from 'node:http'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openMode, openSection, say, shot, settle } from './helpers'

/** A port nothing listens on right now. */
function freePort(): Promise<number> {
  return new Promise((done) => {
    const s = createServer().listen(0, '127.0.0.1', () => {
      const { port } = s.address() as { port: number }
      s.close(() => done(port))
    })
  })
}

const PAGE = `<!doctype html><title>Harbor demo</title>
<style>body{font:16px system-ui;margin:40px;background:#f6f3ee;color:#1d1b18}button{font:inherit;padding:6px 14px}</style>
<h1>Harbor is afloat</h1>
<p id="count">Clicked 0 times</p>
<button id="more" onclick="n=(window.n||0)+1;document.getElementById('count').textContent='Clicked '+n+' times'">Count</button>
<input id="name" placeholder="Name" oninput="document.getElementById('hello').textContent='Hello, '+this.value">
<p id="hello"></p>
<p id="iso"></p><script>document.getElementById('iso').textContent = 'node:' + typeof require + ' process:' + typeof process + ' shell:' + typeof window.bosunShell</script>
<a href="about.html">About</a>
<iframe src="EMBED" width="300" height="80"></iframe>`

test('the browser pane: the owner and the agent open pages in it, and the project runs from the panel', async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-browser-'))
  const repo = join(tmp, 'harbor')
  const port = await freePort()
  execFileSync('git', ['init', '-q', '-b', 'main', repo])
  // A document from another site inside the page, as claude.ai shows an artifact.
  const embed = httpServer((_req, res) => res.writeHead(200, { 'content-type': 'text/html' }).end('<p>Drawn inside the frame</p>'))
  await new Promise<void>((done) => embed.listen(0, '127.0.0.1', done))
  const embedUrl = `http://127.0.0.1:${(embed.address() as { port: number }).port}/`
  writeFileSync(join(repo, 'index.html'), PAGE.replace('EMBED', embedUrl))
  writeFileSync(join(repo, 'about.html'), '<!doctype html><title>About Harbor</title><h1>About this demo</h1><script>console.error("about is unfinished")</script>')
  writeFileSync(join(repo, '.env'), 'SECRET=hunter2\n')
  writeFileSync(join(repo, 'NOTES.md'), '# Markdown plan\n\nSome **bold words** here.\n')
  writeFileSync(join(repo, 'package.json'), JSON.stringify({ name: 'harbor', scripts: { dev: 'node server.mjs' } }))
  writeFileSync(
    join(repo, 'server.mjs'),
    `import { createServer } from 'node:http'
createServer((req, res) => {
  // A page that leaves for another site a moment after it is asked to.
  if (req.url === '/slow') return void setTimeout(() => res.writeHead(302, { location: 'http://127.0.0.1:${port}/other' }).end(), 1500)
  res.setHeader('content-type', 'text/html')
  res.end(req.url === '/other' ? '<title>Elsewhere</title><h1>Another site entirely</h1>' : '<title>Dev server</title><h1>Served live</h1><a href="/slow">Leave</a>')
}).listen(${port}, '127.0.0.1', () => console.log('ready on http://localhost:${port}/'))\n`,
  )

  const t = await launch()
  const { page, rpc } = t
  try {
    const added = rpc<{ project: { id: string }; bot: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    const tab = page.getByTestId('browser-tab')
    const address = page.getByTestId('browser-address')
    const web = page.locator(`[data-testid="pane-web"][data-bot="${added.bot.id}"]`)
    const lastReply = page.locator('[data-role="bot"][data-status="done"]').last()

    // The header's globe opens the Browser tab. Nothing is open: it says how to get something.
    await openMode(page, 'browser')
    await expect(tab).toHaveAttribute('data-open', 'false')
    await expect(page.getByTestId('browser-empty')).toContainText('Nothing open')
    await expect(page.getByTestId('browser-suggested')).toContainText('npm run dev')
    await shot(page, 'browser-empty.png')

    // The owner types a file of the project: it is drawn exactly over the tab's body.
    await address.fill('index.html')
    await address.press('Enter')
    await expect(tab).toHaveAttribute('data-open', 'true')
    await expect(web).toHaveAttribute('data-shown', 'true')
    await expect(web).toHaveAttribute('data-loading', 'false')
    await expect(address).toHaveValue('index.html')
    const holder = await page.getByTestId('browser-holder').boundingBox()
    const frame = await web.boundingBox()
    expect(Math.abs(frame!.x - holder!.x) + Math.abs(frame!.y - holder!.y) + Math.abs(frame!.width - holder!.width) + Math.abs(frame!.height - holder!.height)).toBeLessThan(2)

    // The bot reads the page the owner opened, clicks and types in it, and takes its picture.
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Harbor is afloat')
    // The page is a stranger: nothing of the app or of Node is in it.
    await expect(lastReply).toContainText('node:undefined process:undefined shell:undefined')
    // A frame from another site inside it is read too.
    await expect(lastReply).toContainText('Drawn inside the frame')
    await say(page, '[[do:browser_click {"target":"Count"}]] [[do:browser_type {"selector":"#name","text":"Mira"}]] [[show:browser_read {}]]')
    await expect(lastReply).toContainText('Clicked 1 times')
    await expect(lastReply).toContainText('Hello, Mira')
    await say(page, '[[show:browser_screenshot {}]]')
    await expect(page.locator('[data-role="bot"] img').last()).toBeVisible()
    await expect(lastReply).toContainText('browser_screenshot')
    await shot(page, 'browser-pane.png')

    // With another tab open the page is kept off screen, and the bot can still use it and take its picture.
    await openMode(page, 'overview')
    await expect(web).toHaveAttribute('data-shown', 'false')
    const pictures = await page.locator('[data-role="bot"] img').count()
    await say(page, '[[do:browser_click {"target":"Count"}]] [[show:browser_screenshot {}]] [[show:browser_read {}]]')
    const asked = Date.now()
    await expect(lastReply).toContainText('Clicked 2 times', { timeout: 20_000 })
    expect(Date.now() - asked).toBeLessThan(5000)
    await expect(page.locator('[data-role="bot"] img')).toHaveCount(pictures + 1)
    const drawn = await page.locator('[data-role="bot"] img').last().evaluate((img: HTMLImageElement) => img.naturalWidth * img.naturalHeight)
    expect(drawn).toBeGreaterThan(100_000)
    // The bot opens another page: the tab follows, and the bot gets its text and console errors.
    await say(page, '[[show:browser_open {"url":"about.html"}]]')
    await expect(lastReply).toContainText('About this demo')
    await expect(lastReply).toContainText('about is unfinished')
    await expect(tab).toBeVisible()
    await expect(address).toHaveValue('about.html')
    // Back goes to the page before.
    await page.getByTestId('browser-back').click()
    await expect(address).toHaveValue('index.html')

    // Busy in another mode, a page the bot opens only puts a dot on the Browser icon.
    await openMode(page, 'source')
    await say(page, '[[show:browser_open {"url":"about.html"}]]')
    await expect(lastReply).toContainText('About this demo')
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'source')
    await expect(page.getByTestId('mode-browser')).toHaveAttribute('data-dot', 'true')
    await openMode(page, 'browser')
    await expect(page.getByTestId('mode-browser')).not.toHaveAttribute('data-dot', 'true')
    await expect(address).toHaveValue('about.html')
    // With the panel hidden, the page comes on screen, marked with who opened it.
    await page.keyboard.press('Meta+Period')
    await expect(page.getByTestId('panel')).toHaveCount(0)
    await say(page, '[[show:browser_open {"url":"index.html"}]]')
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'browser')
    await expect(page.getByTestId('opened-by')).toContainText('Opened by')
    await expect(address).toHaveValue('index.html')

    // Tabs: a new one starts empty with the address ready; the bot works in the tab in front and
    // the other keeps its page.
    const tabItems = page.getByTestId('browser-tab-item')
    await page.getByTestId('browser-new-tab').click()
    await expect(tabItems).toHaveCount(2)
    await expect(page.getByTestId('browser-empty')).toBeVisible()
    await expect(address).toBeFocused()
    await address.fill('about.html')
    await address.press('Enter')
    await expect(address).toHaveValue('about.html')
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('About this demo')
    await tabItems.first().click()
    await expect(address).toHaveValue('index.html')
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Harbor is afloat')
    // A Markdown file shows formatted.
    await tabItems.last().click()
    await expect(address).toHaveValue('about.html')
    await address.fill('NOTES.md')
    await address.press('Enter')
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Markdown plan')
    await expect(lastReply).toContainText('(NOTES.md)')
    await expect(lastReply).not.toContainText('**bold')
    await shot(page, 'browser-tabs.png')
    // Closing the tab in front brings the other back; with one tab the strip goes.
    await page.getByTestId('browser-tab-close').last().click()
    await expect(page.getByTestId('browser-tabs')).toHaveCount(0)
    await expect(address).toHaveValue('index.html')

    // Not a file of the project: neither the owner nor the bot gets a hidden file.
    await address.fill('.env')
    await address.press('Enter')
    await expect(page.getByTestId('browser-wrong')).toBeVisible()
    await say(page, '[[show:browser_open {"url":".env"}]]')
    await expect(lastReply).toContainText('error')
    await expect(lastReply).not.toContainText('hunter2')

    // Another site: the bot has to ask first. Refused, nothing is loaded.
    await say(page, '[[show:browser_open {"url":"https://example.com/"}]]')
    const ask = page.locator('[data-block="approval"][data-decided="false"]')
    await expect(ask).toContainText('wants to open example.com')
    await ask.getByRole('button', { name: 'Deny' }).click()
    await expect(lastReply).toContainText('denied')
    await expect(address).toHaveValue('index.html')

    // The bot closes the pane.
    await say(page, '[[do:browser_close {}]]')
    await expect(tab).toHaveAttribute('data-open', 'false')
    await expect(web).toHaveCount(0)

    // Info > Run: one click adds what the project looks like it runs with, one starts it, one opens it.
    await openSection(page, 'commands')
    const run = page.locator('[data-testid="panel-section"][data-section="commands"]')
    await expect(run.getByTestId('panel-command-suggested')).toContainText('npm run dev')
    await run.getByTestId('panel-command-add').click()
    const command = run.getByTestId('command')
    await expect(command).toContainText('npm run dev')
    await command.getByTestId('command-start').click()
    await expect(command).toHaveAttribute('data-status', 'running')
    await command.getByTestId('command-port').click({ timeout: 20_000 })
    await expect(tab).toBeVisible()
    await expect(address).toHaveValue(`localhost:${port}`)
    await expect(web).toHaveAttribute('data-loading', 'false')
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Served live')
    await shot(page, 'browser-run.png')
    // The page leaves for another site while the bot is at it: what was checked is not what
    // would be read, so nothing of the new site is given out. Asked again, it is checked afresh.
    await say(page, '[[do:browser_click {"target":"Leave"}]] [[show:browser_read {}]]')
    await expect(lastReply).toContainText('browser_read', { timeout: 20_000 })
    await expect(lastReply).not.toContainText('Another site entirely')
    await expect(address).toHaveValue(`127.0.0.1:${port}/other`)
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Another site entirely')
    await page.getByTestId('browser-back').click()
    await expect(address).toHaveValue(`localhost:${port}`)

    // The bot stops it and wants it started again: starting asks the owner.
    await say(page, '[[do:run_stop {"name":"dev"}]] [[show:run_list {}]]')
    await expect(lastReply).toContainText('stopped')
    await page.getByTestId('composer').fill('[[show:run_start {"name":"dev"}]]')
    await page.getByTestId('composer').press('Enter')
    const approval = page.locator('[data-block="approval"][data-decided="false"]')
    await expect(approval).toBeVisible()
    await approval.getByRole('button', { name: 'Allow once' }).click()
    await expect(lastReply).toContainText(String(port), { timeout: 20_000 })

    // The owner stops it. The empty tab then starts it and opens its page when it is up.
    await page.getByTestId('browser-close').click()
    rpc('command.stop', { project_id: added.project.id, name: 'dev' })
    await page.getByTestId('browser-start').click()
    await expect(address).toHaveValue(`localhost:${port}`, { timeout: 20_000 })
    await expect(web).toHaveAttribute('data-loading', 'false')
    // A server that is gone: one line says so and offers to start it.
    rpc('command.stop', { project_id: added.project.id, name: 'dev' })
    // Stopped is asked; the server is gone once its port refuses.
    await expect.poll(() => fetch(`http://127.0.0.1:${port}/`).then(() => 'up', () => 'down'), { timeout: 10_000 }).toBe('down')
    await page.getByTestId('browser-reload').click()
    await expect(page.getByTestId('browser-failed')).toContainText('Could not load')
    await page.getByTestId('browser-failed-start').click()
    await expect(page.getByTestId('browser-failed')).toHaveCount(0, { timeout: 20_000 })
    await expect(web).toHaveAttribute('data-loading', 'false')
    // Closed with it running: the empty tab offers the running server.
    await page.getByTestId('browser-close').click()
    await expect(page.getByTestId('browser-open-port')).toContainText(`localhost:${port}`)
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await settle(page, 250)
    await shot(page, 'browser-empty-light.png')
    await page.getByTestId('browser-open-port').click()
    await expect(web).toHaveAttribute('data-loading', 'false')
    await shot(page, 'browser-pane-light.png')
    rpc('command.stop', { project_id: added.project.id, name: 'dev' })
  } finally {
    embed.close()
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
