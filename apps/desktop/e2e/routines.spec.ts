import { expect, test } from '@playwright/test'
import { launch, openSection, shot } from './helpers'

test('an automation agent shows its routines and run history', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    const bot = rpc<{ id: string }>('bot.create', { name: 'Nightwatch', colour: '#2fd9c4', kind: 'automation' })
    rpc('routine.create', {
      bot_id: bot.id, name: 'Morning builds', prompt: 'Check the builds and say what needs me.',
      triggers: [{ type: 'cron', expr: '0 9 * * 1-5' }], timezone: 'UTC',
    })
    rpc('routine.create', {
      bot_id: bot.id, name: 'Deploy hook', prompt: 'Say what was deployed.', triggers: [{ type: 'webhook', secret: '' }], filters: ['deploy'],
    })
    await page.locator('[data-testid="bot-row"][data-bot="Nightwatch"]').click()
    await openSection(page, 'routines')

    const routine = page.getByTestId('routine').filter({ hasText: 'Morning builds' })
    await expect(routine.getByTestId('routine-when')).not.toBeEmpty()
    await routine.getByRole('button', { name: 'Morning builds' }).click()
    await expect(routine).toContainText('0 9 * * 1-5 · UTC')

    // Run now: the chat shows what started the turn, the reply, and the run lands in the history.
    await routine.getByTestId('routine-run').click()
    await expect(page.locator('[data-block="routine_event"]')).toContainText('Morning builds')
    await expect(page.getByTestId('messages')).toContainText('All builds are green.')
    await expect(routine.locator('[data-testid="run"][data-status="done"]')).toHaveCount(1)
    await shot(page, 'm5-routines.png')

    await routine.getByTestId('routine-pause').click()
    await expect(routine).toHaveAttribute('data-active', 'false')
    await expect(routine.getByTestId('routine-when')).toHaveText('Paused')
  } finally {
    await t.close()
  }
})
