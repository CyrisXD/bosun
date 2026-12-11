import { execFileSync } from 'node:child_process'
import { expect, test } from '@playwright/test'
import { launch, shot } from './helpers'

// Starts a real container, so it only runs when asked for: BOSUN_DOCKER_E2E=1 pnpm e2e
test.skip(!process.env.BOSUN_DOCKER_E2E, 'needs Docker: set BOSUN_DOCKER_E2E=1')

test('an automation bot shows its browser, and the owner can step in', async () => {
  const t = await launch()
  const { page, rpc } = t
  const bot = rpc<{ id: string }>('bot.create', { name: 'Scout', colour: '#2fd9c4', kind: 'automation' })
  const container = `bosun-${bot.id.replaceAll('_', '-')}`
  try {
    await page.locator('[data-testid="bot-row"][data-bot="Scout"]').click()
    await expect(page.getByTestId('computer-status')).toHaveText('Not started yet')

    // The bot opens a page and posts a screenshot; its computer starts for that.
    const html = '<title>Status</title><body style=font:32px/1.4_sans-serif;padding:48px><h1>All systems normal</h1><button id=ack onclick=document.querySelector(`h1`).textContent=`Acknowledged`>Acknowledge</button>'
    const box = page.getByRole('textbox', { name: 'Message Scout' })
    await box.fill(`[[say:Here is the status page.]] [[do:browser_open {"url":"data:text/html,${html}"}]] [[do:browser_screenshot {}]]`)
    await box.press('Enter')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(1, { timeout: 90_000 })
    const posted = page.locator('[data-block="image"]')
    await expect(posted).toHaveAttribute('src', /^data:image\/png/)
    await expect(page.getByTestId('computer-status')).toHaveText('Running')
    const live = page.getByTestId('computer-view')
    await expect(live).toBeVisible()
    await shot(page, 'm8-computer.png')

    // Take control: click the button in the live view, then read the page back through the bot.
    const size = await live.evaluate((img: HTMLImageElement) => ({ w: img.clientWidth, nw: img.naturalWidth }))
    const scale = size.w / size.nw
    await live.click({ position: { x: 130 * scale, y: 190 * scale } })
    await box.fill('[[show:browser_read {}]]')
    await box.press('Enter')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(2)
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Acknowledged')

    await page.getByTestId('computer-toggle').click()
    await expect(page.getByTestId('computer-status')).toHaveText('Stopped')
  } finally {
    try {
      rpc('bot.delete', { id: bot.id })
    } catch {
      // Fall through to the backstop below.
    }
    for (const args of [['rm', '-f', container], ['volume', 'rm', container]]) {
      try {
        execFileSync('docker', args, { stdio: 'ignore' })
      } catch {
        // Already gone.
      }
    }
    await t.close()
  }
})
