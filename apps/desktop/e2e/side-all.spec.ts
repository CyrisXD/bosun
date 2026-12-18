import { expect, test } from '@playwright/test'
import { launch, secondDaemon, shot } from './helpers'

// Pairing links go through the one system clipboard: one test at a time.
test.describe.configure({ mode: 'serial' })

test('the agent list puts every machine together, and agents of any machine share its sections', async () => {
  const t = await launch()
  const mini = await secondDaemon('Mini')
  const { app, page, rpc } = t
  const row = (name: string) => page.locator(`[data-testid="bot-row"][data-bot="${name}"]`)
  const tile = (name: string) => page.locator(`[data-testid="section-tile"][data-section="${name}"]`)
  try {
    // This machine with the usual sections, as the other has them.
    const kinds = (id: string, name: string, kind: string, icon: string) => ({ id, name, kinds: [kind], icon })
    rpc('side.set', {
      rev: rpc<{ rev: number }>('side.get').rev,
      sections: [kinds('s_projects', 'Projects', 'project', 'folder'), kinds('s_bots', 'Agents', 'bot', 'bot'), kinds('s_automations', 'Automations', 'automation', 'clock'), kinds('s_groups', 'Groups', 'group', 'users')],
      folders: [], places: [], order: [],
    })
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Nightly', colour: '#a78bfa', kind: 'automation' })
    mini.rpc('bot.create', { name: 'Brook', colour: '#ffb86b', kind: 'personal' })
    mini.rpc('bot.create', { name: 'Backup', colour: '#2fd9c4', kind: 'automation' })
    await tile('Agents').click()
    await expect(row('Ada')).toBeVisible()

    await app.evaluate(({ clipboard }, text) => clipboard.writeText(text), mini.link())
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await page.getByTestId('host-add').click()
    await expect(page.locator('[data-testid="host-row"][data-host="Mini"]')).toContainText('Online')
    await page.keyboard.press('Escape')

    // By machine (as before): each machine's sections under its name.
    await expect(page.getByTestId('rail-host')).toHaveCount(2)
    await expect(tile('Automations')).toHaveCount(2)

    // All together: one set of sections; the automations of both machines in one.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await page.locator('[data-testid="side-mode"] [data-mode="all"]').click()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('rail-host')).toHaveCount(0)
    // Not arranged yet: still every section this machine's owner arranged, even an empty one.
    await expect(tile('Groups')).toHaveCount(1)
    await expect(tile('Automations')).toHaveCount(1)
    await tile('Automations').click()
    await expect(row('Nightly')).toBeVisible()
    await expect(row('Backup')).toBeVisible()
    await expect(row('Backup').getByTestId('row-host')).toContainText(/mini/i)
    await shot(page, 'side-all.png')

    // The first change to the list of every machine: a new section shows, is saved once, and stays.
    await page.getByTestId('rail-new').click()
    await page.getByTestId('side-name').fill('Testers')
    await page.getByTestId('side-submit').click()
    await expect(tile('Testers')).toHaveCount(1)
    await expect.poll(() => rpc<{ sections: { name: string }[] }>('side.get_all').sections.filter((s) => s.name === 'Testers').length).toBe(1)
    await page.waitForTimeout(500)
    await expect(tile('Testers')).toHaveCount(1)
    await expect(tile('Groups')).toHaveCount(1)
    await expect(page.getByTestId('side-note')).toHaveCount(0)

    // A bot of the other machine goes where the owner drags it, and stays there.
    await tile('Agents').click()
    await expect(row('Brook')).toBeVisible()
    await row('Brook').dragTo(tile('Automations'))
    await expect(row('Brook')).toHaveCount(0)
    await tile('Automations').click()
    await expect(row('Brook')).toBeVisible()
    await expect(row('Nightly')).toBeVisible()
    const miniId = mini.rpc<{ id: string }>('host.info').id
    const brook = mini.rpc<{ id: string; name: string }[]>('bot.list').find((b) => b.name === 'Brook')!
    const kept = rpc<{ rev: number; places: { key: string; section: string }[]; sections: { id: string; name: string }[] }>('side.get_all')
    const automations = kept.sections.find((s) => s.name === 'Automations')!.id
    expect(kept.places).toContainEqual(expect.objectContaining({ key: `bot:${miniId}/${brook.id}`, section: automations }))
    // The machine's own list is not changed by it.
    expect(mini.rpc<{ rev: number }>('side.get').rev).toBe(0)

    // By machine again: each its own, as it was.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="general"]').click()
    await page.locator('[data-testid="side-mode"] [data-mode="machine"]').click()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('rail-host')).toHaveCount(2)
  } finally {
    await t.close()
    mini.stop()
  }
})
