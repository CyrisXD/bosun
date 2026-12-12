import { type Locator, type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, shot } from './helpers'

interface Row { name: string; colour: string }

/** The colour a face is painted in once it has eased there. */
const painted = (face: Locator) => expect.poll(() => face.locator('radialGradient stop').first().getAttribute('stop-color'), { timeout: 5000 })

/** Pick a colour in the system picker, the way the picker reports it to the page. */
const pickCustom = (scope: Locator | Page, hex: string) => scope.getByTestId('colour-custom-input').fill(hex)

async function themed(page: Page, name: string): Promise<void> {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
    await shot(page, `${name}-${theme}.png`)
  }
  await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
}

test('a custom colour is picked, shown on the bot and kept after a restart', async () => {
  test.setTimeout(90_000)
  let t = await launch()
  let { page, rpc } = t
  const repo = mkdtempSync(join(tmpdir(), 'bosun-tint-'))
  execFileSync('git', ['init', '-q', '-b', 'main'], { cwd: repo })
  writeFileSync(join(repo, 'README.md'), '# tint\n')
  try {
    // New bot: the presets, then the custom circle, which starts unpicked.
    await page.getByTestId('empty-new-bot').click()
    await page.getByTestId('create-bot-kind').locator('[data-kind="personal"]').click()
    const form = page.getByTestId('create-bot')
    await expect(form.locator('[data-colour]')).toHaveCount(9)
    const custom = form.locator('[data-colour="Custom"]')
    await expect(custom).toHaveAttribute('aria-checked', 'false')
    await page.getByTestId('bot-name').fill('Ember')
    await pickCustom(form, '#ff8800')
    await expect(custom).toHaveAttribute('aria-checked', 'true')
    await expect(form.locator('[aria-checked="true"][data-colour]')).toHaveCount(1)
    await expect(form.getByTestId('colour-custom-dot')).toHaveCSS('background-color', 'rgb(255, 136, 0)')
    await painted(page.getByTestId('create-bot-face')).toBe('rgb(255,136,0)')
    await themed(page, 'custom-colour-new-bot')
    await page.getByTestId('create-bot-submit').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Ember')
    expect(rpc<Row[]>('bot.list').find((b) => b.name === 'Ember')?.colour).toBe('#ff8800')
    await painted(page.locator('[data-testid="bot-row"][data-bot="Ember"] svg').first()).toBe('rgb(255,136,0)')

    // Profile: the custom circle is the picked one; a new pick moves the face at once and is saved once it rests.
    await page.getByTestId('open-bot-settings').click()
    await openSection(page, 'profile')
    const profileCustom = page.locator('[data-colour="Custom"]')
    await expect(profileCustom).toHaveAttribute('aria-checked', 'true')
    await pickCustom(page, '#e0457b')
    await painted(page.getByTestId('profile-face')).toBe('rgb(224,69,123)')
    await expect.poll(() => rpc<Row[]>('bot.list').find((b) => b.name === 'Ember')?.colour).toBe('#e0457b')
    await themed(page, 'custom-colour-profile')
    // A preset takes the pick back; the custom circle goes back to its rainbow.
    await page.locator('[data-colour="Violet"]').click()
    await expect(profileCustom).toHaveAttribute('aria-checked', 'false')
    await expect.poll(() => rpc<Row[]>('bot.list').find((b) => b.name === 'Ember')?.colour).toBe('#9a6bff')
    await pickCustom(page, '#e0457b')
    await expect.poll(() => rpc<Row[]>('bot.list').find((b) => b.name === 'Ember')?.colour).toBe('#e0457b')

    // Quit and start again: the custom colour is still the bot's.
    t = await t.restart()
    ;({ page, rpc } = t)
    await painted(page.locator('[data-testid="bot-row"][data-bot="Ember"] svg').first()).toBe('rgb(224,69,123)')
    await page.locator('[data-testid="bot-row"][data-bot="Ember"]').click()
    await page.getByTestId('open-bot-settings').click()
    await openSection(page, 'profile')
    await expect(page.locator('[data-colour="Custom"]')).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByTestId('colour-custom-dot')).toHaveCSS('background-color', 'rgb(224, 69, 123)')
    await page.keyboard.press('Escape')

    // New project: the same row; its manager wears the custom colour.
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-project').click()
    const dialog = page.getByTestId('new-project-dialog')
    await page.getByTestId('new-project-path').fill(repo)
    await expect(dialog.locator('[data-colour]')).toHaveCount(9)
    await pickCustom(dialog, '#33aa77')
    await expect(dialog.locator('[data-colour="Custom"]')).toHaveAttribute('aria-checked', 'true')
    await painted(page.getByTestId('new-project-face')).toBe('rgb(51,170,119)')
    await themed(page, 'custom-colour-new-project')
    await page.getByTestId('new-project-submit').click()
    await expect.poll(() => rpc<Row[]>('project.list')[0]?.colour).toBe('#33aa77')

    // Project settings: a custom pick there is saved too, and the manager follows it.
    await page.getByTestId('tab-settings').click()
    await openSection(page, 'project')
    await expect(page.locator('[data-colour="Custom"]')).toHaveAttribute('aria-checked', 'true')
    await pickCustom(page, '#5566dd')
    await expect.poll(() => rpc<Row[]>('project.list')[0]?.colour).toBe('#5566dd')
    await expect.poll(() => rpc<(Row & { kind: string })[]>('bot.list').find((b) => b.kind === 'project')?.colour).toBe('#5566dd')
    await themed(page, 'custom-colour-project')
  } finally {
    await t.close()
    rmSync(repo, { recursive: true, force: true })
  }
})
