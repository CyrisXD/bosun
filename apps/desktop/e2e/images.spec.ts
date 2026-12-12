import { expect, test } from '@playwright/test'
import { copyFileSync, mkdirSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join } from 'node:path'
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

    // The preview server stops; the pictures are the daemon's own now.
    await new Promise<void>((ok) => server.close(() => ok()))
    const again = await t.restart()
    try {
      await again.page.locator('[data-testid="bot-row"][data-bot="Painter"]').click()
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
