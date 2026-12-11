import { expect, test } from '@playwright/test'
import { launch, shot } from './helpers'

test('a group chat routes by mention and shares a memory', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'group-member' })
    rpc('bot.create', { name: 'Juno', colour: '#ff9d5c', kind: 'group-member' })
    rpc('bot.create', { name: 'Vega', colour: '#b48cff', kind: 'group-member' })
    await expect(page.getByTestId('bot-row')).toHaveCount(3)

    // Make the group from the palette.
    await page.keyboard.press('ControlOrMeta+k')
    await page.keyboard.type('New group')
    await page.keyboard.press('Enter')
    await page.getByTestId('group-name').fill('Launch')
    await expect(page.getByTestId('create-group-submit')).toBeDisabled()
    await page.locator('[data-testid="group-member"][data-bot="Atlas"]').click()
    await page.locator('[data-testid="group-member"][data-bot="Juno"]').click()
    await page.getByTestId('create-group-submit').click()
    await expect(page.getByTestId('group-row')).toHaveCount(1)
    await expect(page.getByTestId('chat-title')).toHaveText('Launch')
    await expect(page.getByTestId('group-panel-member')).toHaveCount(2)

    // Two mentions, two replies, in the order they were named. Each reply carries its bot's name.
    const box = page.getByRole('textbox', { name: /Message Launch/ })
    await box.fill('@Juno and @Atlas: are we ready? [[say:Ready on my side.]]')
    await box.press('Enter')
    const replies = page.locator('[data-role="bot"][data-status="done"]')
    await expect(replies).toHaveCount(2)
    await expect(replies.nth(0)).toContainText('Juno')
    await expect(replies.nth(1)).toContainText('Atlas')

    // One bot asks another; the group memory a bot writes shows in the panel.
    await box.fill('@Atlas [[say:Juno says the tag is cut.]] [[do:bot_message {"to":"Juno","message":"is the tag cut?"}]] [[do:group_memory_write {"text":"Release day is Friday."}]]')
    await box.press('Enter')
    await expect(replies).toHaveCount(3)
    await expect(replies.nth(2).locator('[data-block="bot_message"]')).toContainText('Messaged Juno')
    await expect(page.getByTestId('group-memory')).toHaveValue('Release day is Friday.')
    await shot(page, 'm6-group.png')
  } finally {
    await t.close()
  }
})
