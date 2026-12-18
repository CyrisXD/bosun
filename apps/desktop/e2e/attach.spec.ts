import { readdirSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test } from '@playwright/test'
import { launch, shot } from './helpers'

interface Msg {
  role: string
  blocks: { type: string; text?: string; name?: string; path?: string }[]
}

// A 1×1 PNG.
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='

test('a picture pastes into the message box, and files dropped on the chat are attached', async () => {
  const t = await launch()
  const { page, rpc, home } = t
  try {
    const bot = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    const field = page.getByTestId('composer')
    await field.click()

    // Paste a picture copied from a screenshot: it is attached with a name that says when, and a preview.
    await field.evaluate((el, png) => {
      const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0))
      const dt = new DataTransfer()
      dt.items.add(new File([bytes], 'image.png', { type: 'image/png' }))
      el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }))
    }, PNG)
    const chips = page.getByTestId('attachment')
    await expect(chips).toHaveCount(1)
    await expect(chips.first()).toHaveAttribute('data-name', /^Pasted \d{4}-\d\d-\d\d .*\.png$/)
    await expect(chips.first().getByTestId('attachment-preview')).toBeVisible()
    await expect(field).toHaveValue('')

    // Drag files over the chat: the box says it takes them; drop them anywhere on the window.
    await page.evaluate(() => {
      const dt = new DataTransfer()
      dt.items.add(new File(['some notes'], 'notes.txt', { type: 'text/plain' }))
      window.dispatchEvent(new DragEvent('dragover', { dataTransfer: dt, bubbles: true, cancelable: true }))
    })
    await expect(page.getByTestId('drop-hint')).toBeVisible()
    await shot(page, 'composer-drop.png')
    await page.evaluate(() => {
      const dt = new DataTransfer()
      dt.items.add(new File(['some notes'], 'notes.txt', { type: 'text/plain' }))
      document.querySelector('[data-testid="message-list"], main, body')!.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }))
    })
    await expect(page.getByTestId('drop-hint')).toBeHidden()
    await expect(chips).toHaveCount(2)
    await expect(chips.nth(1)).toHaveAttribute('data-name', 'notes.txt')
    await expect(field).toBeFocused()
    await shot(page, 'composer-attached.png')

    // A chip can be taken off again.
    await chips.nth(1).getByRole('button').click()
    await expect(chips).toHaveCount(1)

    // Sent: the agent's message carries the file, which the host keeps.
    await field.fill('what is in this?')
    await page.getByTestId('send').click()
    await expect(chips).toHaveCount(0)
    await expect
      .poll(() => JSON.stringify(rpc<Msg[]>('chat.messages', { chat_id: bot.chat_id }).find((m) => m.role === 'user')?.blocks ?? []))
      .toMatch(/Pasted .*\.png/)
    const kept = readdirSync(join(home, 'home', 'uploads'))
    expect(kept.length).toBe(2)
  } finally {
    await t.close()
  }
})
