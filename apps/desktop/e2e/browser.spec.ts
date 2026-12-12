import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, say, shot } from './helpers'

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
<a href="about.html">About</a>`

test('the browser pane: the owner and the bot open pages in it, and the project runs from the panel', async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-browser-'))
  const repo = join(tmp, 'harbor')
  const port = await freePort()
  execFileSync('git', ['init', '-q', '-b', 'main', repo])
  writeFileSync(join(repo, 'index.html'), PAGE)
  writeFileSync(join(repo, 'about.html'), '<!doctype html><title>About Harbor</title><h1>About this demo</h1><script>console.error("about is unfinished")</script>')
  writeFileSync(join(repo, '.env'), 'SECRET=hunter2\n')
  writeFileSync(join(repo, 'package.json'), JSON.stringify({ name: 'harbor', scripts: { dev: 'node server.mjs' } }))
  writeFileSync(
    join(repo, 'server.mjs'),
    `import { createServer } from 'node:http'
createServer((_, res) => res.setHeader('content-type', 'text/html').end('<title>Dev server</title><h1>Served live</h1>')).listen(${port}, '127.0.0.1', () => console.log('ready on http://localhost:${port}/'))\n`,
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
    await page.getByTestId('open-browser').click()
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
    await say(page, '[[do:browser_click {"target":"Count"}]] [[do:browser_type {"selector":"#name","text":"Mira"}]] [[show:browser_read {}]]')
    await expect(lastReply).toContainText('Clicked 1 times')
    await expect(lastReply).toContainText('Hello, Mira')
    await say(page, '[[show:browser_screenshot {}]]')
    await expect(page.locator('[data-role="bot"] img').last()).toBeVisible()
    await shot(page, 'browser-pane.png')

    // The bot opens another page: the tab follows, and the bot gets its text and console errors.
    await page.getByTestId('tab-chat').click()
    await say(page, '[[show:browser_open {"url":"about.html"}]]')
    await expect(lastReply).toContainText('About this demo')
    await expect(lastReply).toContainText('about is unfinished')
    await expect(tab).toBeVisible()
    await expect(address).toHaveValue('about.html')
    // Back goes to the page before.
    await page.getByTestId('browser-back').click()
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
    await page.getByTestId('tab-chat').click()
    const run = page.locator('[data-testid="panel-section"][data-section="commands"]')
    await expect(run.getByTestId('panel-command-suggested')).toContainText('npm run dev')
    await run.getByTestId('panel-command-add').click()
    const command = run.getByTestId('panel-command')
    await expect(command).toContainText('npm run dev')
    await command.getByTestId('panel-command-start').click()
    await expect(command).toHaveAttribute('data-status', 'running')
    await command.getByTestId('panel-command-open').click({ timeout: 20_000 })
    await expect(tab).toBeVisible()
    await expect(address).toHaveValue(`localhost:${port}`)
    await expect(web).toHaveAttribute('data-loading', 'false')
    await say(page, '[[show:browser_read {}]]')
    await expect(lastReply).toContainText('Served live')
    await shot(page, 'browser-run.png')

    // The bot stops it and wants it started again: starting asks the owner.
    await say(page, '[[do:run_stop {"name":"dev"}]] [[show:run_list {}]]')
    await expect(lastReply).toContainText('stopped')
    await page.getByTestId('composer').fill('[[show:run_start {"name":"dev"}]]')
    await page.getByTestId('composer').press('Enter')
    const approval = page.locator('[data-block="approval"][data-decided="false"]')
    await expect(approval).toBeVisible()
    await approval.getByRole('button', { name: 'Allow once' }).click()
    await expect(lastReply).toContainText(String(port), { timeout: 20_000 })

    // Closed with nothing running: the empty tab offers the running server.
    await page.getByTestId('browser-close').click()
    await expect(page.getByTestId('browser-open-port')).toContainText(`localhost:${port}`)
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await page.waitForTimeout(250)
    await shot(page, 'browser-empty-light.png')
    await page.getByTestId('browser-open-port').click()
    await expect(web).toHaveAttribute('data-loading', 'false')
    await shot(page, 'browser-pane-light.png')
    rpc('command.stop', { project_id: added.project.id, name: 'dev' })
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
