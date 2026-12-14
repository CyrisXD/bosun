import { expect, test } from '@playwright/test'
import { daemon, shot } from './helpers'

test('a reply the owner has not read is marked on Home, and opening the chat on the phone reads it for every device', async ({ page }) => {
  const host = await daemon('Studio')
  const { rpc } = host
  try {
    const ada = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Ada', colour: '#ff7ab6', kind: 'personal' })
    rpc('bot.create', { name: 'Juno', colour: '#44e3ff', kind: 'personal' })
    const unread = (): number => rpc<{ id: string; unread: number }[]>('bot.list').find((b) => b.id === ada.id)!.unread
    await page.goto('/')
    await page.getByTestId('pair-link').fill(host.link())
    await page.getByTestId('pair-add').tap()
    const home = page.getByTestId('home')
    await expect(home).toBeVisible()

    // Ada answers (asked from the Mac): her row on Home is unread, Juno's is not.
    rpc('chat.send', { chat_id: ada.chat_id, text: 'what is left?' })
    await expect.poll(unread).toBe(1)
    const row = home.locator('[data-testid="bot-row"][data-bot="Ada"]')
    await expect(row).toHaveAttribute('data-unread', 'true')
    await expect(row.getByTestId('unread-dot')).toBeVisible()
    await expect(home.locator('[data-testid="bot-row"][data-bot="Juno"]')).toHaveAttribute('data-unread', 'false')
    await shot(page, 'unread-phone.png')

    // Opened on the phone: read on the host, so the Mac clears too.
    await row.tap()
    await expect(page.getByTestId('chat')).toBeVisible()
    await expect.poll(unread).toBe(0)
    await page.getByTestId('back').tap()
    await expect(row).toHaveAttribute('data-unread', 'false')
  } finally {
    host.stop()
  }
})
