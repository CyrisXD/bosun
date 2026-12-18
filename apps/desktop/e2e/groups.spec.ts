import { expect, test } from '@playwright/test'
import { launch, openSection, shot } from './helpers'

test('a group chat routes by mention and shares a memory', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Juno', colour: '#ff9d5c', kind: 'personal' })
    rpc('bot.create', { name: 'Vega', colour: '#b48cff', kind: 'personal' })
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

    // Edit the group: rename it (the faces at the top), add a member, remove one. Two is the least a group can have.
    await page.getByTestId('panel-hero').getByTestId('hero-edit').click()
    await page.getByTestId('group-rename').fill('Launch crew')
    await page.getByTestId('group-rename').press('Enter')
    await expect(page.getByTestId('chat-title')).toHaveText('Launch crew')
    await expect(page.getByTestId('group-row')).toContainText('Launch crew')
    await openSection(page, 'members')
    await expect(page.getByTestId('group-member-remove')).toHaveCount(0)
    await page.getByTestId('group-member-add').selectOption({ label: 'Vega' })
    await expect(page.getByTestId('group-panel-member')).toHaveCount(3)
    const vega = page.locator('[data-testid="group-panel-member"][data-bot="Vega"]')
    await vega.hover()
    await vega.getByTestId('group-member-remove').click()
    await expect(page.getByTestId('group-panel-member')).toHaveCount(2)
    expect(rpc<{ name: string; bot_ids: string[] }[]>('group.list')[0]).toMatchObject({ name: 'Launch crew' })
    expect(rpc<{ bot_ids: string[] }[]>('group.list')[0].bot_ids).toHaveLength(2)

    // Typing @ offers the members first, then the host's other bots; Enter writes the name.
    const composer = page.getByTestId('composer')
    await composer.pressSequentially('@ju')
    await expect(page.getByTestId('mention-name')).toHaveText(['Juno'])
    await composer.press('Enter')
    await expect(composer).toHaveValue('@Juno ')
    await composer.pressSequentially('and @')
    await expect(page.getByTestId('mention-name')).toHaveText(['Atlas', 'Juno', 'Everyone', 'Vega'])
    await expect(page.getByTestId('mention-detail')).toHaveText(['In this group', 'In this group', 'Every member', 'Agent'])
    await composer.press('ArrowDown')
    await composer.press('Tab')
    await expect(composer).toHaveValue('@Juno and @Juno ')
    await composer.fill('')

    // Two mentions, two replies, in the order they were named. Each reply carries its agent's name.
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
    await openSection(page, 'memory')
    await expect(page.getByTestId('group-memory')).toHaveValue('Release day is Friday.')
    await shot(page, 'm6-group.png')
  } finally {
    await t.close()
  }
})
