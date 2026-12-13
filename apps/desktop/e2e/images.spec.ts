import { expect, test } from '@playwright/test'
import { copyFileSync, mkdirSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { ROOT, launch, say, shot } from './helpers'

const PICTURE = join(ROOT, 'docs/screenshots/needs-bar.png')
const JPEG = join(import.meta.dirname, 'fixtures/picture.jpg')

test("a bot's pictures from its own computer show in the chat, and stay", async () => {
  const t = await launch()
  const { page, rpc } = t
  // A preview server like the one a bot starts for its work.
  const server = createServer((_, res) => {
    res.writeHead(200, { 'Content-Type': 'image/png' })
    res.end(readFileSync(PICTURE))
  })
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok))
  const port = (server.address() as AddressInfo).port
  try {
    const bot = rpc<{ id: string }>('bot.create', { name: 'Painter', colour: '#44e3ff', kind: 'personal' })
    const work = join(t.home, 'home/bots', bot.id, 'work')
    mkdirSync(join(work, 'out'), { recursive: true })
    copyFileSync(PICTURE, join(work, 'out/shot.png'))
    copyFileSync(JPEG, join(work, 'out/shot.jpg'))
    await page.locator('[data-testid="bot-row"][data-bot="Painter"]').click()

    const post = (url: string, alt: string) => `[[do:chat_block ${JSON.stringify({ block: { type: 'image', url, alt } })}]]`
    await say(
      page,
      [
        'here are the pictures',
        post(`http://127.0.0.1:${port}/screenshot.png`, 'From the preview server'),
        post('out/shot.png', 'A PNG in my folder'),
        post(`file://${join(work, 'out/shot.jpg')}`, 'A JPEG in my folder'),
      ].join(' '),
    )
    const images = page.locator('img[data-block="image"]')
    await expect(images).toHaveCount(3)
    await expect
      .poll(() => images.evaluateAll((els) => els.every((e) => (e as HTMLImageElement).naturalWidth > 100)))
      .toBe(true)
    // The JPEG is sent as a JPEG, not passed off as a PNG.
    await expect(images.nth(2)).toHaveAttribute('src', /^data:image\/jpeg;base64,/)
    await shot(page, 'chat-images.png')

    // A click opens a picture at full size; Escape or a click outside it closes it.
    await page.getByTestId('image-open').first().click()
    const viewer = page.getByTestId('image-viewer')
    await expect(viewer).toBeVisible()
    await expect(viewer.locator('img')).toHaveAttribute('src', /^data:image\/png;base64,/)
    await shot(page, 'chat-image-open.png')
    await page.keyboard.press('Escape')
    await expect(viewer).toBeHidden()
    await page.getByTestId('image-open').nth(1).click()
    await expect(viewer).toBeVisible()
    await viewer.click({ position: { x: 5, y: 5 } })
    await expect(viewer).toBeHidden()

    // The preview server stops; the pictures are the daemon's own now.
    await new Promise<void>((ok) => server.close(() => ok()))
    const again = await t.restart()
    try {
      // The app opens on the chat that was open when it closed, with no click.
      const after = again.page.locator('img[data-block="image"]')
      await expect(after).toHaveCount(3)
      await expect
        .poll(() => after.evaluateAll((els) => els.every((e) => (e as HTMLImageElement).naturalWidth > 100)))
        .toBe(true)
    } finally {
      await again.close()
    }
  } finally {
    server.close()
    await t.close().catch(() => {})
  }
})

test("an old chat's pictures come back after the repair, and a gone one is a tidy placeholder", async () => {
  const t = await launch()
  const server = createServer((_, res) => {
    res.writeHead(200, { 'Content-Type': 'image/png' })
    res.end(readFileSync(PICTURE))
  })
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok))
  const port = (server.address() as AddressInfo).port
  let again: Awaited<ReturnType<typeof launch>> | undefined
  try {
    t.rpc('bot.create', { name: 'Painter', colour: '#44e3ff', kind: 'personal' })
    await t.page.locator('[data-testid="bot-row"][data-bot="Painter"]').click()
    await say(t.page, 'hello')
    await expect(t.page.locator('[data-role="bot"][data-status="done"]')).toHaveCount(1)
    const id = await t.page.locator('[data-role="bot"]').getAttribute('data-mid')

    // The message as it was saved before pictures were copied: it names the bot's computer.
    const old = [
      { type: 'text', text: 'Before vs after' },
      { type: 'image', url: `http://127.0.0.1:${port}/screenshot.png`, alt: 'Tuned scene: a bee on a sunflower' },
      { type: 'image', url: 'out/deleted.png', alt: 'A picture whose file is gone' },
      { type: 'image', url: 'http://example.com/remote.png', alt: 'A picture the app may not load' },
    ]
    const db = new DatabaseSync(join(t.home, 'home/bosun.db'))
    db.prepare('UPDATE messages SET blocks = ? WHERE id = ?').run(JSON.stringify(old), id)
    db.close()

    again = await t.restart()
    await again.page.locator('[data-testid="bot-row"][data-bot="Painter"]').click()
    const pictures = again.page.locator('img[data-block="image"]')
    await expect(pictures).toHaveCount(1)
    await expect.poll(() => pictures.evaluate((e) => (e as HTMLImageElement).naturalWidth)).toBeGreaterThan(100)
    const missing = again.page.locator('[data-block="image-missing"]')
    await expect(missing).toHaveCount(2)
    await expect(missing.first()).toContainText('Picture no longer available')
    await expect(missing.first()).toContainText('A picture whose file is gone')
    await shot(again.page, 'chat-images-old.png')
  } finally {
    server.close()
    await (again ?? t).close().catch(() => {})
  }
})
