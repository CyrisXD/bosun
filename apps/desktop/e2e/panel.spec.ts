import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { type Launched, launch, say, shot } from './helpers'

test('the right panel follows what is open, folds, resizes and remembers', async () => {
  // A temp repo with a bare "remote" next to it: one commit not pushed, one file not committed.
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-panel-'))
  const repo = join(tmp, 'harbor')
  mkdirSync(repo)
  const git = (...args: string[]) =>
    execFileSync('git', ['-C', repo, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  writeFileSync(join(repo, '.gitignore'), '.bosun/\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'first')
  execFileSync('git', ['init', '-q', '--bare', '-b', 'main', join(tmp, 'remote.git')])
  git('remote', 'add', 'origin', join(tmp, 'remote.git'))
  git('push', '-q', '-u', 'origin', 'main')
  writeFileSync(join(repo, 'CHANGELOG.md'), '# changes\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'changelog')
  writeFileSync(join(repo, 'todo.txt'), 'later\n')

  let t: Launched = await launch()
  try {
    let { page, rpc } = t
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const juno = rpc<{ id: string }>('bot.create', { name: 'Juno', colour: '#ff7ab6', kind: 'personal' })
    const night = rpc<{ id: string }>('bot.create', { name: 'Nightwatch', colour: '#2fd9c4', kind: 'automation' })
    rpc('routine.create', { bot_id: night.id, name: 'Morning builds', prompt: 'Check the builds.', triggers: [{ type: 'cron', expr: '0 9 * * 1-5' }], timezone: 'UTC' })
    const added = rpc<{ project: { id: string }; bot: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    rpc('project.update', { id: added.project.id, run_commands: [{ name: 'Dev server', command: 'pnpm dev' }] })
    rpc('item.add', { bot_id: atlas.id, title: 'Renew the domain', status: 'needs_you' })
    rpc('item.add', { bot_id: added.bot.id, title: 'Cut the release', status: 'in_progress' })
    rpc('group.create', { name: 'Launch', bot_ids: [atlas.id, juno.id] })

    const panel = page.getByTestId('panel')
    const sections = (): Promise<(string | null)[]> =>
      panel.locator('[data-testid="panel-section"], [data-testid="computer"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-section') ?? 'computer'))
    const section = (id: string) => panel.locator(`[data-testid="panel-section"][data-section="${id}"]`)

    // A personal bot: face, status, Items, Routines.
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await expect(panel).toHaveAttribute('data-kind', 'personal')
    // It has an item that waits for the owner, so it says so.
    await expect(page.getByTestId('panel-status')).toHaveText('Renew the domain')
    await page.locator('[data-testid="bot-row"][data-bot="Juno"]').click()
    await expect(page.getByTestId('panel-status')).toHaveText('Idle')
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    expect(await sections()).toEqual(['usage', 'items', 'routines'])
    await expect(section('items').getByTestId('item')).toHaveText('Renew the domain')
    await expect(panel.locator('textarea, input, select')).toHaveCount(0)
    await shot(page, 'm12-panel-bot.png')

    // An automation: Routines first, then its computer, then Items.
    await page.locator('[data-testid="bot-row"][data-bot="Nightwatch"]').click()
    await expect(panel).toHaveAttribute('data-kind', 'automation')
    expect(await sections()).toEqual(['usage', 'routines', 'computer', 'items'])
    await expect(section('routines').getByTestId('routine')).toContainText('Morning builds')

    // A project's chat: the repo's state, then Workers, Pull requests, Items, Run commands, Routines.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(panel).toHaveAttribute('data-kind', 'project')
    expect(await sections()).toEqual(['usage', 'workers', 'pulls', 'items', 'commands', 'routines'])
    await expect(page.getByTestId('panel-git')).toHaveAttribute('data-branch', 'main')
    await expect(page.getByTestId('git-ahead')).toHaveText('1')
    await expect(page.getByTestId('git-behind')).toHaveText('0')
    await expect(page.getByTestId('git-changed')).toHaveText('1 changed')
    await expect(section('commands').getByTestId('panel-command')).toContainText('pnpm dev')
    await expect(section('items').getByTestId('item')).toHaveText('Cut the release')
    await say(page, '[[do:worker_start {"name":"notes","task":"add notes [[write:a.txt one]] [[write:b.txt two]] [[commit:add notes]] [[sleep:60000]]"}]]')
    const worker = section('workers').getByTestId('panel-worker')
    await expect(worker).toContainText('notes')
    await expect(worker).toContainText('bosun/notes')
    await expect(worker.getByTestId('worker-diff')).toHaveText('+2 −0', { timeout: 15_000 })
    await expect(page.getByTestId('panel-status')).toHaveText('1 worker running')
    await shot(page, 'm12-panel-project.png')
    // The same in the light theme.
    await page.evaluate(() => (document.documentElement.dataset.theme = 'light'))
    await page.waitForTimeout(400)
    await shot(page, 'panel-light-info.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'dark'))
    // A worker row opens its terminal.
    await worker.click()
    await expect(page.getByTestId('terminal-drawer')).toBeVisible()

    // The Overview tab: worktrees and what happened lately.
    await page.getByTestId('tab-overview').click()
    await expect(panel).toHaveAttribute('data-kind', 'overview')
    expect(await sections()).toEqual(['workers', 'pulls', 'commands', 'items', 'activity', 'worktrees'])
    await expect(panel.getByTestId('overview-worktree')).toHaveCount(2)
    await expect(panel.locator('[data-testid="overview-worktree"][data-branch="bosun/notes"]').getByTestId('worktree-diff')).toHaveText('+2 −0')
    await expect(panel.getByTestId('overview-activity').filter({ hasText: 'Worker notes started' })).toHaveCount(1)
    await expect(panel.getByTestId('overview-activity').filter({ hasText: 'Tracking Cut the release' })).toHaveCount(1)
    // Source control and Settings are tabs of the panel too; the chat stays beside them.
    await page.getByTestId('tab-source').click()
    await expect(panel).toHaveAttribute('data-kind', 'source')
    await expect(panel.getByTestId('source-control')).toBeVisible()
    await page.getByTestId('tab-settings').click()
    await expect(panel).toHaveAttribute('data-kind', 'settings')
    await expect(panel.getByTestId('project-settings')).toBeVisible()
    await expect(page.getByTestId('composer')).toBeVisible()
    await page.getByTestId('tab-chat').click()

    // A group: members, the memory they share, their items.
    await page.getByTestId('group-row').click()
    await expect(panel).toHaveAttribute('data-kind', 'group')
    expect(await sections()).toEqual(['members', 'memory', 'items'])
    await expect(section('members').getByTestId('group-panel-member')).toHaveCount(2)
    await expect(section('items').getByTestId('item')).toHaveText('Renew the domain')

    // Folding is remembered per kind of view: a personal bot's Items fold, a project's stay open.
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await section('items').getByTestId('panel-section-toggle').click()
    await expect(section('items')).toHaveAttribute('data-collapsed', 'true')
    await expect(section('items').getByTestId('item')).toHaveCount(0)
    await page.locator('[data-testid="bot-row"][data-bot="Juno"]').click()
    await expect(section('items')).toHaveAttribute('data-collapsed', 'true')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(section('items')).toHaveAttribute('data-collapsed', 'false')

    // Resize by dragging its edge: from 300 px up to what leaves the chat its room.
    const width = async (): Promise<number> => Math.round((await panel.boundingBox())?.width ?? 0)
    const widest = Number(await page.getByTestId('panel-resize').getAttribute('aria-valuemax'))
    expect(widest).toBeGreaterThan(500)
    expect(await width()).toBe(420)
    const drag = async (dx: number): Promise<void> => {
      const box = await page.getByTestId('panel-resize').boundingBox()
      if (!box) throw new Error('no resize handle')
      const [x, y] = [box.x + box.width / 2, box.y + 200]
      await page.mouse.move(x, y)
      await page.mouse.down()
      await page.mouse.move(x + dx / 2, y)
      await page.mouse.move(x + dx, y)
      await page.mouse.up()
    }
    await drag(-60)
    expect(await width()).toBe(480)
    await drag(-900)
    expect(await width()).toBe(widest)
    // The chat keeps its room.
    expect(Math.round((await page.getByTestId('chat').boundingBox())?.width ?? 0)).toBeGreaterThanOrEqual(380)
    await drag(900)
    expect(await width()).toBe(300)
    await drag(-80)
    expect(await width()).toBe(380)

    // The header button and Cmd+. hide and show it.
    await page.getByTestId('tab-chat').click()
    await page.keyboard.press('ControlOrMeta+.')
    await expect(panel).toHaveCount(0)
    await page.keyboard.press('ControlOrMeta+.')
    await expect(panel).toBeVisible()
    await page.getByTestId('toggle-panel').click()
    await expect(panel).toHaveCount(0)
    await page.getByTestId('toggle-panel').click()

    // Quit and start again: the width and the folded section are as they were left.
    rpc('worker.stop', { id: rpc<{ id: string }[]>('worker.list', {})[0].id })
    t = await t.restart()
    ;({ page, rpc } = t)
    const again = page.getByTestId('panel')
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await expect(again.locator('[data-testid="panel-section"][data-section="items"]')).toHaveAttribute('data-collapsed', 'true')
    await expect(again.locator('[data-testid="panel-section"][data-section="routines"]')).toHaveAttribute('data-collapsed', 'false')
    expect(Math.round((await again.boundingBox())?.width ?? 0)).toBe(380)
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(again.locator('[data-testid="panel-section"][data-section="items"]')).toHaveAttribute('data-collapsed', 'false')
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
