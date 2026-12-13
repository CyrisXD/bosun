import { expect, test } from '@playwright/test'
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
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

    // A click opens a picture at full size, with the chat's other pictures around it.
    await page.getByTestId('image-open').first().click()
    const viewer = page.getByTestId('image-viewer')
    await expect(viewer).toBeVisible()
    const big = page.getByTestId('image-big')
    await expect(big).toHaveAttribute('src', /^data:image\/png;base64,/)
    await expect(page.getByTestId('image-count')).toHaveText('1 of 3')
    await page.waitForTimeout(200) // the 120 ms fade
    await shot(page, 'chat-image-open.png')
    // ← and → step through them; Escape closes.
    await page.keyboard.press('ArrowRight')
    await expect(page.getByTestId('image-count')).toHaveText('2 of 3')
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.press('ArrowLeft')
    await expect(page.getByTestId('image-count')).toHaveText('3 of 3')
    await page.keyboard.press('Escape')
    await expect(viewer).toBeHidden()
    // A click on the picture itself closes it (it used to swallow the click).
    await page.getByTestId('image-open').nth(1).click()
    await expect(viewer).toBeVisible()
    await big.click()
    await expect(viewer).toBeHidden()
    // So does a click on the dark band beside a letterboxed picture.
    await page.getByTestId('image-open').nth(1).click()
    const box = (await big.boundingBox())!
    await page.mouse.click(Math.max(5, box.x - 30), box.y + box.height / 2)
    await expect(viewer).toBeHidden()
    // A double click zooms to the picture's own pixels (at least 2×); zoomed in, a click does
    // not close it (it may be the end of a drag); 0 fits it again.
    await page.getByTestId('image-open').first().click()
    await big.dblclick()
    const zoom = () => big.evaluate((e) => Number(/scale\(([\d.]+)\)/.exec((e as HTMLElement).style.transform)?.[1] ?? 1))
    await expect.poll(zoom).toBeGreaterThanOrEqual(2)
    await big.click()
    await expect(viewer).toBeVisible()
    await page.keyboard.press('0')
    await expect.poll(zoom).toBe(1)
    // Save puts it in Downloads (the test's folder) with its description as the name.
    await page.getByTestId('image-save').click()
    await expect(page.getByTestId('image-note')).toHaveText('Saved to Downloads')
    await expect.poll(() => existsSync(join(t.home, 'saved', 'From the preview server.png'))).toBe(true)
    // Escape gives the keyboard back to the picture that opened it.
    await page.keyboard.press('Escape')
    await expect(viewer).toBeHidden()
    await expect(page.getByTestId('image-open').first()).toBeFocused()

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

test("a picture the owner attaches shows as a picture and opens in the viewer; other files stay chips", async () => {
  const t = await launch()
  try {
    const bot = t.rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Painter', colour: '#44e3ff', kind: 'personal' })
    await t.page.locator('[data-testid="bot-row"][data-bot="Painter"]').click()
    const notes = join(t.home, 'notes.txt')
    writeFileSync(notes, 'not a picture')
    t.rpc('chat.send', {
      chat_id: bot.chat_id,
      text: 'look at these',
      attachments: [
        { name: 'needs-bar.png', path: PICTURE },
        { name: 'notes.txt', path: notes },
      ],
    })
    const mine = t.page.locator('img[data-block="image"]')
    await expect(mine).toHaveCount(1)
    await expect(mine).toHaveAttribute('alt', 'needs-bar.png')
    await expect(t.page.locator('[data-block="attachment"]')).toHaveText(/notes\.txt/)
    await t.page.getByTestId('image-open').click()
    await expect(t.page.getByTestId('image-viewer')).toBeVisible()
  } finally {
    await t.close()
  }
})
