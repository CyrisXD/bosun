import { expect, test } from '@playwright/test'
import { launch, openMode } from './helpers'

// No Docker needed: a computer that was never started shows a sketch of its desktop to click, not
// empty space.
test('a computer not started yet shows its desktop sketch', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('bot.create', { name: 'Scout', colour: '#44e3ff', kind: 'automation' })
    await page.locator('[data-testid="bot-row"][data-bot="Scout"]').click()
    await openMode(page, 'computer')
    await expect(page.getByTestId('computer-status')).toHaveText('Not started yet')
    await expect(page.getByTestId('computer-start')).toContainText('Not started. Click to start.')
    await page.getByTestId('computer').screenshot({ path: '/tmp/claude-501/-Users-sudo-PROJECTS-Bosun/a6d58d5f-f301-4177-b33d-f1c983dd8809/scratchpad/computer-idle.png' })
  } finally {
    await t.close()
  }
})
