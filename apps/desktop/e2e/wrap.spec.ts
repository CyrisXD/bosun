import { type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, say, shot } from './helpers'

function makeRepo(): string {
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-wrap-')))
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# meadow\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')
  return repo
}

/** How far the messages area can scroll sideways: 0 when nothing in the chat is wider than it. */
const sideways = (page: Page): Promise<number> => page.getByTestId('messages').evaluate((el) => el.scrollWidth - el.clientWidth)

test('long hand-offs, URLs, code and tables wrap or scroll in their own box; the chat never grows sideways', async () => {
  const repo = makeRepo()
  const t = await launch()
  const { app, page, rpc } = t
  try {
    rpc('project.add', { path: repo, name: 'meadow-scene', colour: '#3d8bff', hello: false })
    await page.getByTestId('main-row').click()
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(1)

    // The main bot hands work to the project's manager with a one-line summary far wider than the window.
    const task = `Add a single run command to this project that starts the scene and opens it in the owner's default browser (macOS). ${'Use the existing dev server and check that the page loads before you report back. '.repeat(4)}`
    const url = `https://example.com/${'a-very-long-path-segment-'.repeat(12)}end?query=${'x'.repeat(120)}`
    await say(page, `[[do:hand_off ${JSON.stringify({ to: 'meadow-scene', task })}]] [[say:Done. ${url}]]`)
    const handoff = page.locator('[data-block="bot_message"]').last()
    await expect(handoff).toContainText('Handed to meadow-scene')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('example.com')

    // A long unbroken word, a wide code block and a wide table in markdown.
    const md = ['`' + 'unbroken'.repeat(30) + '`', '```', 'echo ' + 'z'.repeat(400), '```', '', '| a | b | c |', '|---|---|---|', `| ${'w'.repeat(200)} | ${'y'.repeat(200)} | q |`].join('\n')
    await say(page, `[[say:${md}]]`)
    await expect(page.locator('[data-role="bot"][data-status="done"]').last().locator('table')).toBeVisible()

    for (const size of [[1280, 800], [760, 640]] as const) {
      await app.evaluate(({ BrowserWindow }, [w, h]) => BrowserWindow.getAllWindows()[0]!.setSize(w, h), size)
      await expect.poll(() => sideways(page)).toBe(0)
      // The hand-off sits inside the chat column: its right edge is within the messages area.
      const box = (await handoff.boundingBox())!
      const area = (await page.getByTestId('messages').boundingBox())!
      expect(box.x + box.width).toBeLessThanOrEqual(area.x + area.width)
    }

    // The summary shows two lines until clicked, then all of it; still nothing goes sideways.
    const text = handoff.getByTestId('bot-message-text')
    const folded = (await text.boundingBox())!.height
    await text.click()
    await expect(text).toHaveAttribute('aria-expanded', 'true')
    expect((await text.boundingBox())!.height).toBeGreaterThan(folded)
    await expect.poll(() => sideways(page)).toBe(0)

    await handoff.scrollIntoViewIfNeeded()
    for (const theme of ['dark', 'light']) {
      await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await shot(page, `chat-wrap-${theme}.png`)
    }
  } finally {
    await t.close()
  }
})
