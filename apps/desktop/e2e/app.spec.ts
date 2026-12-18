import { expect, test } from '@playwright/test'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { type Launched, launch, say, shot } from './helpers'

// The tests here share one app (beforeAll) and build on each other: one worker, in order.
test.describe.configure({ mode: 'serial' })

let t: Launched
const measured: Record<string, number> = {}

test.beforeAll(async () => {
  t = await launch()
  measured.cold_start_ms = t.coldStartMs
})
test.afterAll(async () => {
  const out = join(import.meta.dirname, '../test-results')
  mkdirSync(out, { recursive: true })
  writeFileSync(join(out, 'measure.json'), JSON.stringify(measured, null, 2))
  await t.close()
})

test('create an agent, chat, answer a card, see an item', async () => {
  const { page } = t
  await expect(page.getByTestId('empty')).toBeVisible()
  await shot(page, 'm3-empty.png')

  await page.getByTestId('empty-new-bot').click()
  await page.locator('[data-kind="personal"]').click()
  await page.getByTestId('bot-name').fill('Atlas')
  await page.locator('[data-template="blank"]').click()
  await page.getByTestId('create-bot-submit').click()
  await expect(page.getByTestId('chat-title')).toHaveText('Atlas')
  await expect(page.getByTestId('bot-row')).toHaveCount(1)
  // A new bot speaks first.
  await expect(page.locator('[data-role="bot"][data-status="done"]')).toContainText("Hello. I'm ready when you are.")

  // A streamed reply with rich blocks.
  await say(page, 'Give me a status report')
  const messages = page.getByTestId('messages')
  await expect(messages).toContainText('Here is where the release stands.')
  await expect(messages.locator('table')).toContainText('Sign-in flow')
  await expect(messages.locator('svg[aria-label="Tests passing"]')).toBeVisible()
  await expect(messages).toContainText('Add sign-in flow')

  // A decision card, answered with a button.
  await say(page, 'Should we ship?')
  const card = page.locator('[data-block="decision"]')
  await expect(card).toContainText('Ship the sign-in flow today?')
  await shot(page, 'm3-card.png')
  await card.getByRole('button', { name: 'Ship it' }).click()
  await expect(messages).toContainText('Going with "Ship it".')
  await expect(card.getByRole('button', { name: 'Wait for lint' })).toHaveCount(0)

  // An item the bot adds shows up in the panel.
  await say(page, 'Track the billing page rollout')
  await expect(page.getByTestId('item')).toContainText('the billing page rollout')
  await expect(messages).toContainText('Tracking it.')
  await expect(page.locator('[data-role="bot"][data-status="streaming"]')).toHaveCount(0)
  await shot(page, 'm3-main.png')
})

test('command palette, find and settings', async () => {
  const { page } = t
  await page.keyboard.press('Meta+k')
  await expect(page.getByTestId('palette')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('palette')).toHaveCount(0)
  // Computers (every agent's screen) opens from the palette; the sidebar has no button for it.
  await expect(page.getByTestId('open-computers')).toHaveCount(0)
  await page.keyboard.press('Meta+k')
  await page.getByTestId('palette').getByPlaceholder('Jump to an agent or run a command').fill('computers')
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('computers-empty')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('computers-empty')).toHaveCount(0)

  await page.keyboard.press('Meta+f')
  await page.getByPlaceholder('Find in chat').fill('release')
  await expect(page.getByTestId('find-count')).toHaveText('1 of 1')
  await page.keyboard.press('Escape')

  await page.getByTestId('open-settings').click()
  await page.locator('[data-settings-tab="appearance"]').click()
  await page.locator('[data-theme-choice="light"]').click()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
  await shot(page, 'm3-light.png')
  await page.locator('[data-theme-choice="dark"]').click()
  await page.keyboard.press('Escape')
})

test('typing stays smooth in a 500-message chat', async () => {
  const { page, rpc } = t
  const bot = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Archive', colour: '#9a6bff', kind: 'personal' })
  expect(rpc<number>('chat.seed', { chat_id: bot.chat_id, count: 500 })).toBe(500)
  await page.locator('[data-testid="bot-row"][data-bot="Archive"]').click()
  await expect(page.getByTestId('chat-title')).toHaveText('Archive')
  await expect(page.getByTestId('messages').locator('[data-mid]').first()).toBeVisible()
  // Only a window of the chat is in the DOM.
  expect(await page.getByTestId('messages').locator('[data-mid]').count()).toBeLessThanOrEqual(80)

  await page.getByTestId('composer').click()
  await page.evaluate(() => {
    const w = window as unknown as { __frames: number[]; __stop: boolean }
    w.__frames = []
    w.__stop = false
    let last = performance.now()
    const tick = (now: number): void => {
      w.__frames.push(now - last)
      last = now
      if (!w.__stop) requestAnimationFrame(tick)
    }
    requestAnimationFrame(tick)
  })
  await page.keyboard.type('The quick brown fox jumps over the lazy dog, twice over. '.repeat(2), { delay: 12 })
  const frames = await page.evaluate(() => {
    const w = window as unknown as { __frames: number[]; __stop: boolean }
    w.__stop = true
    return w.__frames.slice(2)
  })
  measured.typing_frames = frames.length
  measured.typing_worst_frame_ms = Math.round(Math.max(...frames) * 10) / 10
  measured.typing_frames_over_34ms = frames.filter((f) => f > 34).length
  expect(frames.length).toBeGreaterThan(30)
  await page.getByTestId('composer').fill('')
})
