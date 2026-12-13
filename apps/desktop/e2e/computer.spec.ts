import { execFileSync } from 'node:child_process'
import { type Locator, expect, test } from '@playwright/test'
import { launch, openMode, say, shot } from './helpers'

// Starts a real container, so it only runs when asked for: BOSUN_DOCKER_E2E=1 pnpm e2e computer
test.skip(!process.env.BOSUN_DOCKER_E2E, 'needs Docker: set BOSUN_DOCKER_E2E=1')

/** How many different colours a live screen shows: a blank or dead screen has one. */
async function colours(screen: Locator): Promise<number> {
  return screen.locator('canvas').evaluate((c: HTMLCanvasElement) => {
    const data = c.getContext('2d')!.getImageData(0, 0, c.width, c.height).data
    const seen = new Set<number>()
    for (let i = 0; i < data.length; i += 4 * 97) seen.add((data[i]! << 16) | (data[i + 1]! << 8) | data[i + 2]!)
    return seen.size
  })
}

/** The colour a quarter of the way across the middle of a live screen, as "r,g,b". */
async function tint(screen: Locator): Promise<string> {
  return screen.locator('canvas').evaluate((c: HTMLCanvasElement) => {
    const d = c.getContext('2d')!.getImageData(Math.floor(c.width / 4), Math.floor(c.height / 2), 1, 1).data
    return `${d[0]},${d[1]},${d[2]}`
  })
}
const PAGE_BLUE = '207,232,255'

test('the owner watches a bot work on its desktop and takes control', async () => {
  test.setTimeout(240_000)
  const t = await launch()
  const { page, rpc } = t
  const bot = rpc<{ id: string }>('bot.create', { name: 'Scout', colour: '#2fd9c4', kind: 'automation' })
  const container = `bosun-${bot.id.replaceAll('_', '-')}`
  const replies = page.locator('[data-role="bot"][data-status="done"]')
  try {
    await page.locator('[data-testid="bot-row"][data-bot="Scout"]').click()
    await openMode(page, 'computer')
    await expect(page.getByTestId('computer-status')).toHaveText('Not started yet')
    await expect(page.locator('[data-computer-mode="private"]')).toHaveAttribute('aria-checked', 'true')

    // The bot opens a page; its computer starts for that. The page is one big button.
    const html = '<title>Status</title><button style=position:fixed;inset:0;width:100%;height:100%;font:600_56px_sans-serif;background:%23cfe8ff onclick=document.title=this.textContent=`Acknowledged`>All systems normal</button>'
    await say(page, `[[say:Here is the status page.]] [[do:browser_open {"url":"data:text/html,${html}"}]]`)
    await expect(replies).toHaveCount(1, { timeout: 120_000 })
    await expect(page.getByTestId('computer-status')).toHaveText('Running')

    // The panel shows the desktop live: the page the bot opened is on it.
    const screen = page.getByTestId('computer').getByTestId('screen')
    await expect(screen).toHaveAttribute('data-state', 'live', { timeout: 30_000 })
    await expect.poll(() => colours(screen), { timeout: 20_000 }).toBeGreaterThan(3)
    await expect.poll(() => tint(screen), { timeout: 20_000 }).toBe(PAGE_BLUE)
    await shot(page, 'm8-computer.png')

    // Watching only: a click on the screen does nothing on the bot's desktop.
    const box = (await screen.boundingBox())!
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    await say(page, '[[show:browser_read {}]]')
    await expect(replies).toHaveCount(2)
    await expect(replies.last()).toContainText('Status (data:')

    // Take control: now the same click lands.
    await page.getByTestId('computer-control').click()
    await expect(screen).toHaveAttribute('data-control', '1')
    await expect(screen).toHaveAttribute('data-state', 'live', { timeout: 30_000 })
    await expect.poll(() => rpc<{ controlled: boolean }[]>('computer.list')[0]!.controlled).toBe(true)
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    await page.getByTestId('computer-release').click()
    await expect(screen).toHaveAttribute('data-control', '0')
    await expect.poll(() => rpc<{ controlled: boolean }[]>('computer.list')[0]!.controlled).toBe(false)
    await say(page, '[[show:browser_read {}]]')
    await expect(replies).toHaveCount(3)
    await expect(replies.last()).toContainText('Acknowledged (data:')

    // The large view, then every running computer at once.
    await page.getByTestId('computer-large').click()
    const large = page.getByTestId('computers').getByTestId('screen')
    await expect(large).toHaveAttribute('data-state', 'live', { timeout: 30_000 })
    await expect.poll(() => tint(large), { timeout: 20_000 }).toBe(PAGE_BLUE)
    await shot(page, 'm8-computer-large.png')

    // Control in the large view stays with the owner, across a few seconds and the bot trying
    // to act, until they give it back.
    await page.getByTestId('computers-control').click()
    await expect(large).toHaveAttribute('data-control', '1')
    await expect(large).toHaveAttribute('data-state', 'live', { timeout: 30_000 })
    await expect.poll(() => rpc<{ controlled: boolean }[]>('computer.list')[0]!.controlled).toBe(true)
    await page.waitForTimeout(4000)
    await expect(page.getByTestId('computers-release')).toBeVisible()
    await expect(large).toHaveAttribute('data-control', '1')
    await expect(large).toHaveAttribute('data-state', 'live')
    expect(rpc<{ controlled: boolean }[]>('computer.list')[0]!.controlled).toBe(true)
    await page.getByTestId('computers-release').click()
    await expect(large).toHaveAttribute('data-control', '0')
    await expect.poll(() => rpc<{ controlled: boolean }[]>('computer.list')[0]!.controlled).toBe(false)
    await page.getByTestId('computers-back').click()
    const tile = page.getByTestId('computers-tile')
    await expect(tile).toHaveCount(1)
    await expect(tile).toContainText('Scout')
    await expect(tile.getByTestId('screen')).toHaveAttribute('data-state', 'live', { timeout: 30_000 })
    await expect.poll(() => tint(tile.getByTestId('screen')), { timeout: 20_000 }).toBe(PAGE_BLUE)
    await shot(page, 'm8-computers.png')
    await page.keyboard.press('Escape')

    await page.getByTestId('computer-toggle').click()
    await expect(page.getByTestId('computer-status')).toHaveText('Sleeping')
    // Asleep, the panel shows a dimmed desktop; clicking it wakes the computer.
    const wake = page.getByTestId('computer-wake')
    await expect(wake).toBeVisible()
    for (const theme of ['dark', 'light']) {
      await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
      await page.waitForTimeout(500)
      await shot(page, `m8-computer-sleeping-${theme}.png`)
    }
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
    await wake.click()
    await expect(page.getByTestId('computer-status')).toHaveText('Running', { timeout: 60_000 })
    await expect(page.getByTestId('computer').getByTestId('screen')).toHaveAttribute('data-state', 'live', { timeout: 30_000 })
    await page.getByTestId('computer-toggle').click()
    await expect(page.getByTestId('computer-status')).toHaveText('Sleeping')
    await page.getByTestId('open-computers').click()
    await expect(page.getByTestId('computers-empty')).toBeVisible()
    await page.keyboard.press('Escape')

    // Removing the computer asks twice, then the bot is back to choosing a kind.
    await page.getByTestId('computer-remove').click()
    await expect(page.getByTestId('computer-remove')).toContainText('for good')
    await page.getByTestId('computer-remove').click()
    await expect(page.getByTestId('computer-status')).toHaveText('Not started yet')
    await page.locator('[data-computer-mode="team"]').click()
    await expect(page.getByTestId('computer')).toHaveAttribute('data-mode', 'team')
    await expect(page.getByTestId('computer')).toContainText('Its screen and browser stay its own.')
  } finally {
    try {
      rpc('bot.delete', { id: bot.id })
    } catch {
      // Fall through to the backstop below.
    }
    const names = [container, `${container}-desk`]
    for (const args of [...names.map((n) => ['rm', '-f', n]), ...names.map((n) => ['volume', 'rm', n])]) {
      try {
        execFileSync('docker', args, { stdio: 'ignore' })
      } catch {
        // Already gone.
      }
    }
    await t.close()
  }
})
