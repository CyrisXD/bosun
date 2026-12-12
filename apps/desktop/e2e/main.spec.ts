import { expect, test } from '@playwright/test'
import { launch, openSection, say, shot } from './helpers'

interface BotRow {
  id: string
  name: string
  kind: string
}

test('the main bot sits at the top, is made on first open, and manages the rest with cards for what cannot be undone', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    // First run: the main bot is one way in. It is made when asked for, and speaks first.
    const row = page.getByTestId('main-row')
    expect(rpc<BotRow[]>('bot.list')).toHaveLength(0)
    await page.getByTestId('empty-main').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Bosun')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toContainText("Hello. I'm ready when you are.")
    expect(rpc<BotRow[]>('bot.list').map((b) => b.kind)).toEqual(['main'])

    // It sits at the top of the left column, above the search, and is not in the list below.
    await expect(row).toHaveAttribute('data-started', 'true')
    const top = await row.boundingBox()
    const search = await page.getByLabel('Search projects and bots').boundingBox()
    expect(top!.y + top!.height).toBeLessThanOrEqual(search!.y)
    await expect(page.getByTestId('bot-row')).toHaveCount(0)
    // With nothing else yet, the list is simply empty: it does not claim a search found nothing.
    await expect(page.getByTestId('no-match')).toHaveCount(0)
    await page.getByLabel('Search projects and bots').fill('zzz')
    await expect(page.getByTestId('no-match')).toBeVisible()
    await page.getByLabel('Search projects and bots').fill('')
    // Clicking again opens it; there is still one.
    await row.click()
    expect(rpc<BotRow[]>('bot.list')).toHaveLength(1)

    // It makes an automation and a bot: they show up in the list at once, with no card.
    await say(page, '[[show:bot_create {"name":"Scout","kind":"automation","instructions":"Watch the builds."}]]')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Created the bot Scout')
    await say(page, '[[show:bot_create {"name":"Pal","kind":"personal"}]]')
    await expect(page.getByTestId('bot-row')).toHaveCount(2)
    await expect(page.locator('[data-block="approval"]')).toHaveCount(0)

    // A group of the two; the main bot is not on offer as a member.
    await say(page, '[[show:group_create {"name":"Crew","members":["Scout","Pal"]}]]')
    await expect(page.locator('[data-testid="group-row"][data-group="Crew"]')).toBeVisible()
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-group').click()
    await expect(page.getByTestId('group-member')).toHaveCount(2)
    await expect(page.locator('[data-testid="group-member"][data-bot="Bosun"]')).toHaveCount(0)
    await page.keyboard.press('Escape')

    // Deleting asks. The card says what goes, offers Allow or Deny only, and the row shows it needs the owner.
    await say(page, '[[show:bot_delete {"bot":"Pal"}]][[say:I have asked you to confirm deleting Pal.]]')
    const card = page.locator('[data-block="approval"]').last()
    await expect(card).toContainText('Delete the bot Pal')
    await expect(card).toContainText('cannot be undone')
    await expect(card.getByRole('button')).toHaveText(['Allow', 'Deny'])
    await expect(row).toHaveAttribute('data-needs', 'true')
    await expect(page.getByTestId('main-line')).toHaveText('Delete the bot Pal')
    expect(rpc<BotRow[]>('bot.list')).toHaveLength(3)
    await card.scrollIntoViewIfNeeded()
    if (process.env.BOSUN_SHOTS) await page.waitForTimeout(600)
    await shot(page, 'main-card.png')

    // Deny keeps it; asking again and allowing removes it, and the bot says so.
    await card.getByRole('button', { name: 'Deny' }).click()
    await expect(page.locator('[data-role="bot"]').last()).toContainText('The owner denied it')
    expect(rpc<BotRow[]>('bot.list')).toHaveLength(3)
    await say(page, '[[show:group_delete {"group":"Crew"}]]')
    await page.locator('[data-block="approval"]').last().getByRole('button', { name: 'Allow' }).click()
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Deleted the group')
    await expect(page.getByTestId('group-row')).toHaveCount(0)
    await expect(row).toHaveAttribute('data-needs', 'false')

    // Its settings say what it is. Deleting it brings the empty place back.
    await page.getByTestId('tab-settings').click()
    await openSection(page, 'profile')
    await expect(page.getByTestId('bot-kind')).toContainText('Main bot')
    const id = rpc<BotRow[]>('bot.list').find((b) => b.kind === 'main')!.id
    rpc('bot.delete', { id })
    await expect(row).toHaveAttribute('data-started', 'false')
    await expect(row).toContainText('Start')
    await expect(page.getByTestId('main-line')).toHaveText('Manages everything for you')
    await expect(page.getByTestId('bot-row')).toHaveCount(2)
    await page.getByTestId('bot-row').first().click()
    await shot(page, 'main-start.png')
    // Opening it makes a new one.
    await row.click()
    await expect(page.getByTestId('chat-title')).toHaveText('Bosun')
    await expect(row).toHaveAttribute('data-started', 'true')
    expect(rpc<BotRow[]>('bot.list').filter((b) => b.kind === 'main')).toHaveLength(1)
  } finally {
    await t.close()
  }
})
