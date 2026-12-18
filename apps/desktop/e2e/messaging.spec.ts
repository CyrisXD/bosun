import { expect, test } from '@playwright/test'
import { launch, openMode, shot } from './helpers'

// Messaging other bots, per bot: Settings > Tools > Messaging other bots lists each bot that has
// the tool and who it may reach: any bot, or only the ones ticked.

type Bot = { id: string; name: string; settings: { message_allow?: string[] | null } }

test('the owner picks which agents each agent may message', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const a = rpc<Bot>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const b = rpc<Bot>('bot.create', { name: 'Beta', colour: '#ff7ab6', kind: 'personal' })
    rpc<Bot>('bot.create', { name: 'Cleo', colour: '#5cf2a6', kind: 'personal' })
    const allow = (id: string) => rpc<Bot>('bot.get', { id }).settings.message_allow ?? null

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="tools"]').click()
    await page.locator('[data-testid="library-row"][data-name="Messaging other agents"]').click()
    const atlas = page.locator('[data-testid="message-allow-bot"][data-bot="Atlas"]')
    await expect(atlas.getByTestId('message-allow-summary')).toHaveText('Any agent')
    await atlas.locator('button').first().click()
    await atlas.getByTestId('message-allow-any').uncheck()
    await expect.poll(() => allow(a.id)?.length).toBe(2)
    await atlas.locator('[data-testid="message-allow-target"][data-bot="Cleo"] input').uncheck()
    await expect.poll(() => allow(a.id)).toEqual([b.id])
    await expect(atlas.getByTestId('message-allow-summary')).toHaveText('Beta')
    await shot(page, 'messaging-per-bot.png')
    // The main bot is never a choice: it takes work from the owner only.
    await expect(atlas.locator('[data-testid="message-allow-target"][data-bot="Bosun"]')).toHaveCount(0)
    await atlas.getByTestId('message-allow-any').check()
    await expect.poll(() => allow(a.id)).toBeNull()
    await expect(atlas.getByTestId('message-allow-summary')).toHaveText('Any agent')
  } finally {
    await t.close()
  }
})

test('an agent with the messaging tool has a "Who it can message" fold in its panel', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const a = rpc<Bot>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const b = rpc<Bot>('bot.create', { name: 'Beta', colour: '#ff7ab6', kind: 'personal' })
    rpc<Bot>('bot.create', { name: 'Cleo', colour: '#5cf2a6', kind: 'personal' })
    const allow = (id: string) => rpc<Bot>('bot.get', { id }).settings.message_allow ?? null

    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await openMode(page, 'overview')
    const fold = page.locator('[data-testid="panel-section"][data-section="messaging"]')
    await expect(fold).toContainText('Any agent')
    await fold.getByTestId('panel-section-toggle').click()
    await fold.getByTestId('panel-messaging-any').uncheck()
    await expect.poll(() => allow(a.id)?.length).toBe(2)
    await fold.locator('[data-testid="panel-messaging-target"][data-bot="Cleo"] input').uncheck()
    await expect.poll(() => allow(a.id)).toEqual([b.id])
    await expect(fold.locator('[data-testid="panel-messaging-target"][data-bot="Bosun"]')).toHaveCount(0)
    await expect(fold).toContainText('Beta')
    await shot(page, 'messaging-panel.png')

    // Without the tool there is nothing to choose.
    rpc('library.assign', { id: 'builtin:messaging', mode: 'none', bot_ids: [] })
    await expect(fold).toHaveCount(0)
  } finally {
    await t.close()
  }
})
