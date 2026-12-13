import { expect, test } from '@playwright/test'
import { launch, say, shot } from './helpers'

interface Msg {
  role: string
  status: string
  blocks: { type: string; name?: string; text?: string }[]
}

const SKILL = (name: string, desc: string) => `---\nname: ${name}\ndescription: ${desc}\n---\n# ${name}\n`

async function themes(page: import('@playwright/test').Page, name: string): Promise<void> {
  for (const theme of ['light', 'dark']) {
    await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
    await shot(page, `${name}-${theme}.png`)
  }
}

test('/ offers the bot’s skills and Bosun’s commands; a picked skill is a chip the agent is asked to run', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const ada = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    const deploy = rpc<{ id: string }>('library.skill.write', { text: SKILL('deploy', 'Ship the app to the store.') })
    const pdf = rpc<{ id: string }>('library.skill.write', { text: SKILL('pdf-tools', 'Fill and split PDF files.') })
    rpc('library.toggle', { id: deploy.id, bot_id: ada.id, on: true })
    rpc('library.toggle', { id: pdf.id, bot_id: ada.id, on: true })
    await page.locator('[data-testid="bot-row"][data-bot="Ada"]').click()

    // `/` at the start opens the list: skills, then commands, each with a line saying what it does.
    const composer = page.getByTestId('composer')
    const names = page.getByTestId('slash-name')
    await composer.pressSequentially('/')
    await expect(page.getByTestId('slash-group')).toHaveText(['Skills', 'Commands'])
    await expect(names).toHaveText(['/deploy', '/pdf-tools', '/clear', '/compact', '/model', '/thinking', '/approvals', '/remember fact', '/forget', '/usage', '/stop'])
    await expect(page.getByTestId('slash-detail').first()).toHaveText('Ship the app to the store.')
    await themes(page, 'slash-picker')

    // Typing narrows it, by name or by what it does; Esc closes it.
    await composer.pressSequentially('split')
    await expect(names).toHaveText(['/pdf-tools'])
    await composer.press('Escape')
    await expect(page.getByTestId('slash-list')).toHaveCount(0)
    await composer.fill('')

    // `/` in the middle of a line is just a slash.
    await composer.pressSequentially('a/b ')
    await expect(page.getByTestId('slash-list')).toHaveCount(0)
    await composer.fill('')

    // Arrows move, Enter picks: the skill becomes a chip and the rest is its input.
    await composer.pressSequentially('/dep')
    await expect(names).toHaveText(['/deploy'])
    await composer.press('Enter')
    const chip = page.getByTestId('composer-skill')
    await expect(chip).toHaveText('/deploy')
    await expect(composer).toHaveValue('')
    // Backspace at the start takes it away; pick it again with Tab.
    await composer.press('Backspace')
    await expect(chip).toHaveCount(0)
    await composer.pressSequentially('/de')
    await composer.press('Tab')
    await expect(chip).toHaveText('/deploy')
    await composer.pressSequentially('to staging')
    await themes(page, 'slash-chip')
    await composer.press('Enter')

    // The bubble shows the chip; the daemon has it as a field; the fake agent got the skill as its prompt.
    const bubble = page.locator('[data-role="user"]').last()
    await expect(bubble.getByTestId('skill-chip')).toHaveText('/deploy')
    await expect(bubble).toContainText('to staging')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('You said: /bosun:deploy to staging')
    const sent = rpc<Msg[]>('chat.messages', { chat_id: ada.chat_id }).find((m) => m.role === 'user')!
    expect(sent.blocks).toEqual([{ type: 'skill_use', name: 'deploy' }, { type: 'text', text: 'to staging' }])
    await expect(chip).toHaveCount(0)
    await themes(page, 'slash-sent')

    // An unknown /word is the owner's words; `//` sends a literal slash.
    await say(page, '/nope as it is')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toContainText('You said: /nope as it is')
    await say(page, '//etc/hosts')
    await expect(page.locator('[data-role="user"]').last()).toHaveText('/etc/hosts')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(3)
  } finally {
    await t.close()
  }
})

test('/remember, /usage, /stop, /clear and /model run in Bosun with no model call', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const ada = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Ada"]').click()
    const composer = page.getByTestId('composer')
    const note = page.getByTestId('composer-note')

    // /remember: picked from the list it waits for the fact; Enter adds one line to memory.
    await composer.pressSequentially('/rem')
    await composer.press('Enter')
    await expect(composer).toHaveValue('/remember ')
    await composer.pressSequentially('The owner likes tea.')
    await composer.press('Enter')
    await expect(note).toHaveText('Remembered: The owner likes tea.')
    await expect(composer).toHaveValue('')
    expect(rpc<string>('memory.read', { bot_id: ada.id })).toContain('The owner likes tea. · from: owner')
    expect(rpc<Msg[]>('chat.messages', { chat_id: ada.chat_id })).toEqual([])
    await themes(page, 'slash-remember')

    // /usage: the bot's spend, inline.
    await say(page, '/usage')
    await expect(note).toHaveText('Ada has spent $0.00 today and $0.00 this month.')

    // /model opens the run menu; Esc gives the field back.
    await say(page, '/model')
    await expect(page.getByTestId('quick-run-menu')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('quick-run-menu')).toHaveCount(0)
    await say(page, '/approvals')
    await expect(page.getByTestId('quick-approval-menu')).toBeVisible()
    await page.keyboard.press('Escape')

    // /stop: the running turn stops.
    await say(page, 'long one [[sleep:8000]]')
    await expect(page.getByTestId('stop')).toBeVisible()
    await composer.pressSequentially('/stop')
    await composer.press('Enter')
    await expect(page.locator('[data-role="bot"]').last()).not.toHaveAttribute('data-status', 'streaming', { timeout: 5000 })
    await expect(page.getByTestId('stop')).toHaveCount(0)

    // /clear goes through the clear dialog.
    await say(page, '/clear')
    await expect(page.getByTestId('clear-dialog')).toBeVisible()
    await page.getByTestId('clear-cancel').click()
    await expect(page.getByTestId('clear-dialog')).toHaveCount(0)
  } finally {
    await t.close()
  }
})
