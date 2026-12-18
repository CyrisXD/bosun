import { expect, test } from '@playwright/test'
import { join } from 'node:path'
import { ROOT, launch, openSection, shot } from './helpers'

// Isolated VM: its computer's size. Picking the VM level shows memory and processors; the
// choice is kept in the agent's settings (the daemon resizes the VM in place on its next message).

type Bot = { id: string; settings: { vm_memory_mb: number; vm_cpus: number } }

test('an isolated agent gets the memory and processors the owner picks', async () => {
  // The stand-in msb: enough for Isolated VM to be offered; no VM is made in this test.
  const t = await launch({ BOSUN_MSB: join(ROOT, 'crates/bosund/tests/fixtures/fake-msb') })
  const { page, rpc } = t
  try {
    const bot = rpc<Bot>('bot.create', { name: 'Boxed', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Boxed"]').click()
    await openSection(page, 'isolation')
    await expect(page.locator('[data-vm-memory]')).toHaveCount(0)
    await page.locator('[data-testid="isolation-level"][data-level="vm"]').click()
    await expect(page.locator('[data-vm-memory="2048"]')).toHaveAttribute('aria-checked', 'true')
    await expect(page.locator('[data-vm-cpus="2"]')).toHaveAttribute('aria-checked', 'true')
    await page.locator('[data-vm-memory="4096"]').click()
    await page.locator('[data-vm-cpus="4"]').click()
    await expect.poll(() => rpc<Bot>('bot.get', { id: bot.id }).settings.vm_cpus).toBe(4)
    expect(rpc<Bot>('bot.get', { id: bot.id }).settings.vm_memory_mb).toBe(4096)
    await expect(page.locator('[data-vm-memory="4096"]')).toHaveAttribute('aria-checked', 'true')
    await page.waitForTimeout(800)
    await expect(page.locator('[data-vm-memory="4096"]')).toHaveAttribute('aria-checked', 'true')
    await expect(page.locator('[data-vm-cpus="4"]')).toHaveAttribute('aria-checked', 'true')
    expect(rpc<Bot>('bot.get', { id: bot.id }).settings.vm_memory_mb).toBe(4096)
    await shot(page, 'vm-size.png')
  } finally {
    await t.close()
  }
})
