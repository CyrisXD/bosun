import { expect, test } from '@playwright/test'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, shot } from './helpers'

interface Msg {
  role: string
  blocks: { type: string; kind?: string; id?: string; name?: string; label?: string; text?: string }[]
}

test('@ in a bot chat tags another bot or a project; the tag is a chip and reaches the daemon', async () => {
  const repo = mkdtempSync(join(tmpdir(), 'bosun-e2e-tag-'))
  const t = await launch()
  const { page, rpc } = t
  try {
    const helper = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Helper', colour: '#44e3ff', kind: 'personal' })
    const researcher = rpc<{ id: string }>('bot.create', { name: 'Researcher', colour: '#b48cff', kind: 'personal' })
    rpc('bot.create', { name: 'Bosun', colour: '#ff9d5c', kind: 'main' })
    const added = rpc<{ project: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', init_git: true, hello: false })
    await page.locator('[data-testid="bot-row"][data-bot="Helper"]').click()

    // @ offers the other bots and the projects: not this chat's bot, the main bot or a manager.
    const composer = page.getByTestId('composer')
    const options = page.getByTestId('mention-option')
    const names = page.getByTestId('mention-name')
    await composer.pressSequentially('Ask @')
    await expect(names).toHaveText(['Researcher', 'Harbor'])
    await expect(page.getByTestId('mention-detail')).toHaveText(['Bot', 'Project'])
    await expect(options.nth(1)).toHaveAttribute('data-kind', 'project')

    // Typing narrows it; Enter picks.
    await composer.pressSequentially('Res')
    await expect(names).toHaveText(['Researcher'])
    for (const theme of ['light', 'dark']) {
      await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await shot(page, `mention-picker-${theme}.png`)
    }
    await composer.press('Enter')
    await expect(composer).toHaveValue('Ask @Researcher ')
    await expect(page.getByTestId('mention-list')).toHaveCount(0)

    // The arrow keys move, and a click picks too.
    await composer.pressSequentially('what changed in @')
    await composer.press('ArrowDown')
    await expect(options.nth(1)).toHaveAttribute('aria-selected', 'true')
    await options.filter({ hasText: 'Harbor' }).click()
    await expect(composer).toHaveValue('Ask @Researcher what changed in @Harbor ')
    await composer.pressSequentially('this week')
    await composer.press('Enter')

    // The sent message draws each tag as a chip, and the daemon has them structured.
    const bubble = page.locator('[data-role="user"]').last()
    await expect(bubble.getByTestId('mention-chip')).toHaveText(['@Researcher', '@Harbor'])
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(1)
    const sent = rpc<Msg[]>('chat.messages', { chat_id: helper.chat_id }).find((m) => m.role === 'user')!
    expect(sent.blocks.filter((b) => b.type === 'mention')).toEqual([
      { type: 'mention', kind: 'bot', id: researcher.id, name: 'Researcher', label: 'Researcher' },
      { type: 'mention', kind: 'project', id: added.project.id, name: 'Harbor', label: 'Harbor' },
    ])
    for (const theme of ['light', 'dark']) {
      await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await shot(page, `mention-chips-${theme}.png`)
    }
  } finally {
    await t.close()
    rmSync(repo, { recursive: true, force: true })
  }
})
