import { expect, test } from '@playwright/test'
import { join } from 'node:path'
import { ROOT, launch, openMode, shot } from './helpers'

// A agent's own picture: from its edit panel the owner picks an image, frames it (drag, zoom,
// turn, flip, fill) and saves it. Every face of that bot shows it, it stays after a reload, and
// "Use the face" brings the drawn face back.

const PICTURE = join(ROOT, 'apps/desktop/resources/icon.png')
type Bot = { id: string; avatar: string | null }

test('an agent gets a framed picture, shown everywhere, and can go back to its face', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const bot = rpc<Bot>('bot.create', { name: 'Pixel', colour: '#ff7ab6', kind: 'personal' })
    const row = page.locator('[data-testid="bot-row"][data-bot="Pixel"]')
    await row.click()
    await openMode(page, 'overview')
    await page.getByTestId('hero-edit').click()
    await page.getByTestId('avatar-file').setInputFiles(PICTURE)
    const dialog = page.getByTestId('avatar-dialog')
    await expect(dialog).toBeVisible()
    await expect(page.getByTestId('avatar-crop').locator('img')).toBeVisible()
    await page.getByTestId('avatar-zoom').fill('2')
    const crop = await page.getByTestId('avatar-crop').boundingBox()
    await page.mouse.move(crop!.x + 120, crop!.y + 120)
    await page.mouse.down()
    await page.mouse.move(crop!.x + 160, crop!.y + 100, { steps: 4 })
    await page.mouse.up()
    await page.getByTestId('avatar-turn').click()
    await page.getByTestId('avatar-flip').click()
    await page.locator('[data-fill="colour"]').click()
    await expect(page.getByTestId('avatar-preview').locator('image[data-avatar]')).toBeVisible()
    await shot(page, 'avatar-crop.png')
    await page.getByTestId('avatar-save').click()
    await expect(dialog).toHaveCount(0)

    await expect.poll(() => rpc<Bot>('bot.get', { id: bot.id }).avatar).not.toBeNull()
    await expect(page.getByTestId('profile-face').locator('image[data-avatar]')).toBeVisible()
    await expect(row.locator('image[data-avatar]')).toBeVisible()
    // The saved picture is a 512 px WebP.
    const url = rpc<{ data_url: string }>('bot.avatar', { bot_id: bot.id }).data_url
    expect(url.startsWith('data:image/webp;base64,')).toBe(true)

    await Promise.all([page.waitForEvent('load'), page.reload()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 30_000 })
    await expect(row.locator('image[data-avatar]')).toBeVisible()

    await row.click()
    await openMode(page, 'overview')
    await page.getByTestId('hero-edit').click()
    await page.getByTestId('avatar-remove').click()
    await expect(row.locator('image[data-avatar]')).toHaveCount(0)
    expect(rpc<Bot>('bot.get', { id: bot.id }).avatar).toBeNull()
  } finally {
    await t.close()
  }
})
