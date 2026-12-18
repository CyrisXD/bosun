import { type Locator, type Page, expect, test } from '@playwright/test'
import { launch, shot } from './helpers'

type Bot = { id: string; name: string; chat_id: string; unread: number }
type Group = { id: string; unread: number }

const botRow = (page: Page, name: string): Locator => page.locator(`[data-testid="bot-row"][data-bot="${name}"]`)
const sideRow = (page: Page, key: string): Locator => page.locator(`[data-testid="side-row"][data-key="${key}"]`)
const tile = (page: Page, name: string): Locator => page.locator(`[data-testid="section-tile"][data-section="${name}"]`)

test('a reply in a chat the owner is not looking at is unread until it is opened, in any section', async () => {
  const t = await launch({ BOSUN_E2E_SECTIONS: 'default' })
  const { page, rpc } = t
  try {
    const atlas = rpc<Bot>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const beta = rpc<Bot>('bot.create', { name: 'Beta', colour: '#ff7ab6', kind: 'personal' })
    const crew = rpc<Group>('group.create', { name: 'Crew', bot_ids: [atlas.id, beta.id] })
    const unread = (id: string): number => rpc<Bot[]>('bot.list').find((b) => b.id === id)!.unread
    const groupUnread = (): number => rpc<Group[]>('group.list').find((g) => g.id === crew.id)!.unread

    await tile(page, 'Agents').click()
    await botRow(page, 'Atlas').click()
    await expect(page.getByTestId('composer')).toBeVisible()

    // Beta answers in the background: its row says so, quietly, apart from the amber of needs-you.
    rpc('chat.send', { chat_id: beta.chat_id, text: 'what is left?' })
    await expect(sideRow(page, `bot:${beta.id}`)).toHaveAttribute('data-unread', 'true')
    await expect(botRow(page, 'Beta').getByTestId('unread-dot')).toBeVisible()
    await expect(botRow(page, 'Beta').getByTestId('needs-dot')).toHaveCount(0)
    expect(unread(beta.id)).toBe(1)
    await expect.poll(() => t.app.evaluate(({ app }) => app.getBadgeCount())).toBe(1)

    // The chat on screen while the window is in the background: its reply waits too.
    await page.evaluate(() => window.dispatchEvent(new Event('blur')))
    rpc('chat.send', { chat_id: atlas.chat_id, text: 'and you?' })
    await expect(sideRow(page, `bot:${atlas.id}`)).toHaveAttribute('data-unread', 'true')
    await expect.poll(() => unread(atlas.id)).toBe(1)
    await shot(page, 'unread-rows.png')
    // Back to the window, at the bottom of that chat: read.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await expect.poll(() => unread(atlas.id)).toBe(0)
    await expect(sideRow(page, `bot:${atlas.id}`)).toHaveAttribute('data-unread', 'false')

    // Opening Beta reads it, here and for every client of the host.
    await botRow(page, 'Beta').click()
    await expect.poll(() => unread(beta.id)).toBe(0)
    await expect(sideRow(page, `bot:${beta.id}`)).toHaveAttribute('data-unread', 'false')

    // A group in another section: its tile carries the dot until the reply is read.
    await botRow(page, 'Atlas').click()
    rpc('chat.send', { chat_id: crew.id, text: '@Beta status?' })
    await expect.poll(groupUnread).toBe(1)
    await expect(tile(page, 'Groups').getByTestId('tile-unread')).toBeVisible()
    await expect(tile(page, 'Groups')).toHaveAttribute('title', /1 unread/)
    await expect(tile(page, 'Agents').getByTestId('tile-unread')).toHaveCount(0)
    await shot(page, 'unread-tile.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await shot(page, 'unread-tile-light.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
    await tile(page, 'Groups').click()
    const group = page.locator('[data-testid="group-row"][data-group="Crew"]')
    await expect(group.getByTestId('unread-dot')).toBeVisible()
    await group.click()
    await expect.poll(groupUnread).toBe(0)
    await expect(tile(page, 'Groups').getByTestId('tile-unread')).toHaveCount(0)

    // "Mark as unread" from the row's menu brings the last reply back; "Mark as read" clears it.
    await tile(page, 'Agents').click()
    await botRow(page, 'Beta').click({ button: 'right' })
    await page.locator('[data-menu="mark-unread"]').click()
    await expect.poll(() => unread(beta.id)).toBe(1)
    await expect(botRow(page, 'Beta').getByTestId('unread-dot')).toBeVisible()
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'light'))
    await shot(page, 'unread-rows-light.png')
    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
    await botRow(page, 'Beta').click({ button: 'right' })
    await page.locator('[data-menu="mark-read"]').click()
    await expect.poll(() => unread(beta.id)).toBe(0)
    await expect.poll(() => t.app.evaluate(({ app }) => app.getBadgeCount())).toBe(0)
  } finally {
    await t.close()
  }
})
