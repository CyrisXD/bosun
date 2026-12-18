import { type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { type Launched, launch, say, shot, settle, reopen } from './helpers'

/** The modes whose icons the panel's top row shows, in order (a group's one mode has none). */
const modes = async (page: Page): Promise<string[]> =>
  (await page.getByTestId('mode-bar').count()) === 0 ? ['overview'] : page.getByTestId('mode-bar').locator('button').evaluateAll((els) => els.map((e) => (e.getAttribute('data-testid') ?? '').replace('mode-', '')))

test('the right panel: one mode at a time, folds that say what is set, widths and modes remembered', async () => {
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

  const t: Launched = await launch()
  try {
    const { page, rpc } = t
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal', instructions: 'Keep the house in order.\nAsk before you buy.' })
    const juno = rpc<{ id: string }>('bot.create', { name: 'Juno', colour: '#ff7ab6', kind: 'personal' })
    const night = rpc<{ id: string }>('bot.create', { name: 'Nightwatch', colour: '#2fd9c4', kind: 'automation' })
    rpc('routine.create', { bot_id: night.id, name: 'Morning builds', prompt: 'Check the builds.', triggers: [{ type: 'cron', expr: '0 9 * * 1-5' }], timezone: 'UTC' })
    const added = rpc<{ project: { id: string }; bot: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    rpc('project.update', { id: added.project.id, run_commands: [{ name: 'Dev server', command: 'pnpm dev' }] })
    rpc('item.add', { bot_id: atlas.id, title: 'Renew the domain', status: 'needs_you' })
    rpc('item.add', { bot_id: added.bot.id, title: 'Cut the release', status: 'in_progress' })
    rpc('group.create', { name: 'Launch', bot_ids: [atlas.id, juno.id] })

    const panel = page.getByTestId('panel')
    const folds = (): Promise<(string | null)[]> => panel.locator('[data-testid="panel-section"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-section')))
    const fold = (id: string) => panel.locator(`[data-testid="panel-section"][data-section="${id}"]`)
    const summary = (id: string) => fold(id).getByTestId('fold-summary')

    // ---- a personal bot: Overview, Browser, Terminal; the Overview's folds in one column ----
    // The widths below are for a window without the sections rail.
    await page.getByTestId('rail-toggle').click()
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    expect(await modes(page)).toEqual(['overview', 'browser', 'terminal', 'device'])
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await expect(page.getByTestId('mode-overview')).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByTestId('panel-status')).toHaveText('Renew the domain')
    // The header is always open: who this is, what runs it, and where it stands.
    const hero = page.getByTestId('panel-hero')
    await expect(hero).toBeVisible()
    await expect(hero.getByTestId('hero-name')).toHaveText('Atlas')
    await expect(hero.getByTestId('hero-model')).toContainText('Fake')
    await expect(hero.getByTestId('hero-speed')).toHaveText('—')
    await expect(hero.getByTestId('hero-today')).toHaveText('$0.00')
    // The pencil on the face edits the name and the colour in place.
    await hero.getByTestId('hero-edit').hover()
    await page.getByTestId('hero-edit').click()
    await expect(page.getByTestId('bot-settings-name')).toHaveValue('Atlas')
    await expect(page.getByTestId('hero-edit-panel').locator('[data-colour]')).toHaveCount(9)
    await page.getByTestId('hero-edit-done').click()
    await expect(page.getByTestId('hero-edit-panel')).toHaveCount(0)
    expect(await folds()).toEqual(['overview', 'agent', 'instructions', 'memory', 'skills', 'isolation', 'approvals', 'messaging', 'vault', 'routines', 'usage', 'danger'])
    // Cards in groups: Setup, Running, then Danger on its own. A lone Tracking card has no heading.
    await expect(panel.getByTestId('panel-group-title')).toHaveText(['Setup', 'Running'])
    // Only Tracking is open; each folded card says what is set.
    await expect(fold('overview')).toHaveAttribute('data-collapsed', 'false')
    await expect(fold('overview').getByTestId('item')).toHaveText('Renew the domain')
    await expect(fold('agent')).toHaveAttribute('data-collapsed', 'true')
    await expect(summary('agent')).toContainText('Fake')
    await expect(summary('instructions')).toHaveText('Keep the house in order.')
    await expect(summary('approvals')).toHaveText('Ask')
    await expect(summary('vault')).toHaveText('Any entry')
    await expect(summary('routines')).toHaveText('None')
    await shot(page, 'panel-mode-overview-dark.png')
    // A bot with nothing tracked has no Tracking card: its top row says so and it opens on Agent.
    await page.locator('[data-testid="bot-row"][data-bot="Juno"]').click()
    await expect(page.getByTestId('panel-status')).toHaveText('Idle · Nothing tracked')
    await expect(fold('overview')).toHaveCount(0)
    await expect(fold('agent')).toHaveAttribute('data-collapsed', 'false')
    await settle(page, 300)
    await shot(page, 'panel-mode-overview-agent-dark.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'light'))
    await settle(page, 300)
    await shot(page, 'panel-mode-overview-agent-light.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'dark'))
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()

    // One fold open at a time: opening one folds the other. Long editing opens a sheet over the chat.
    await fold('agent').getByTestId('panel-section-toggle').click()
    await expect(fold('agent')).toHaveAttribute('data-collapsed', 'false')
    await expect(fold('overview')).toHaveAttribute('data-collapsed', 'true')
    await expect(summary('agent')).toHaveCount(0)
    await expect(summary('overview')).toHaveText('Needs you')
    await fold('instructions').getByTestId('panel-section-toggle').click()
    await expect(fold('agent')).toHaveAttribute('data-collapsed', 'true')
    await expect(fold('instructions')).toHaveAttribute('data-collapsed', 'false')
    await fold('instructions').getByTestId('instructions-edit').click()
    await expect(page.getByTestId('settings-sheet')).toHaveAttribute('data-sheet', 'Instructions')
    await expect(page.getByTestId('bot-instructions')).toHaveValue(/Ask before you buy/)
    await expect(panel).toBeVisible()
    // The panel's keys don't act behind the sheet.
    await page.keyboard.press('Meta+2')
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('settings-sheet')).toHaveCount(0)
    // Nor behind a dialog.
    await page.keyboard.press('Meta+n')
    await expect(page.getByTestId('create-bot-kind')).toBeVisible()
    await page.keyboard.press('Meta+2')
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('create-bot-kind')).toHaveCount(0)

    // ⌘F with focus in the panel filters its folds by title and summary; the chat's find stays shut.
    await fold('agent').getByTestId('panel-section-toggle').focus()
    await page.keyboard.press('Meta+f')
    await expect(page.getByTestId('panel-filter-input')).toBeFocused()
    await expect(page.getByTestId('find-bar')).toHaveCount(0)
    await page.keyboard.type('approv')
    await expect(panel.locator('[data-testid="panel-section"]:visible')).toHaveCount(1)
    await expect(fold('approvals')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('panel-filter')).toHaveCount(0)
    await expect(panel.locator('[data-testid="panel-section"]:visible')).toHaveCount(12)

    // ---- an automation adds Computer; its routines are a fold ----
    await page.locator('[data-testid="bot-row"][data-bot="Nightwatch"]').click()
    expect(await modes(page)).toEqual(['overview', 'browser', 'terminal', 'computer', 'device'])
    await expect(summary('routines')).toHaveText('1 routine')
    await fold('routines').getByTestId('panel-section-toggle').click()
    await expect(fold('routines').getByTestId('routine')).toContainText('Morning builds')
    await page.getByTestId('mode-computer').click()
    await expect(panel).toHaveAttribute('data-mode', 'computer')
    await expect(page.getByTestId('computer-status')).toHaveText('Not started yet')
    await expect(page.getByTestId('computer-settings')).toBeVisible()

    // ---- a project: every mode but Computer; the repo line, workers, pull requests, run ----
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    expect(await modes(page)).toEqual(['overview', 'browser', 'files', 'source', 'terminal', 'device'])
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    expect(await folds()).toEqual(['overview', 'workers', 'pulls', 'commands', 'agent', 'instructions', 'memory', 'skills', 'project', 'isolation', 'approvals', 'messaging', 'vault', 'routines', 'usage', 'danger'])
    await expect(panel.getByTestId('panel-group-title')).toHaveText(['Work', 'Setup', 'Running'])
    await expect(summary('overview')).toHaveText('1 open item')
    await fold('overview').getByTestId('panel-section-toggle').click()
    await expect(page.getByTestId('panel-git')).toHaveAttribute('data-branch', 'main')
    await expect(page.getByTestId('git-ahead')).toHaveText('1')
    await expect(page.getByTestId('git-behind')).toHaveText('0')
    await expect(page.getByTestId('git-changed')).toHaveText('1 changed')
    await expect(fold('overview').getByTestId('item')).toHaveText('Cut the release')
    await expect(summary('commands')).toHaveText('1 command')
    await fold('workers').getByTestId('panel-section-toggle').click()
    // Workers are open on a project by default, with how new ones start under the list.
    await expect(fold('workers')).toHaveAttribute('data-collapsed', 'false')
    await expect(fold('overview')).toHaveAttribute('data-collapsed', 'true')
    await expect(fold('workers').getByTestId('workers-defaults')).toBeVisible()
    await say(page, '[[do:worker_start {"name":"notes","task":"add notes [[write:a.txt one]] [[write:b.txt two]] [[commit:add notes]] [[sleep:60000]]"}]]')
    const worker = fold('workers').getByTestId('overview-worker')
    await expect(worker).toContainText('bosun/notes')
    await expect(worker.getByTestId('overview-worker-diff')).toHaveText('+2 −0', { timeout: 15_000 })
    await expect(page.getByTestId('panel-status')).toHaveText('1 worker running')
    await fold('workers').getByTestId('panel-section-toggle').click()
    await expect(summary('workers')).toHaveText('1 running')
    await fold('workers').getByTestId('panel-section-toggle').click()
    await shot(page, 'panel-mode-overview-project-dark.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'light'))
    // Colours ease over 150 ms: a shot taken at once shows buttons half drawn.
    await settle(page, 300)
    await shot(page, 'panel-mode-overview-project-light.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'dark'))

    // A worker's Terminal button opens the Terminal mode on it.
    await worker.getByTestId('overview-terminal').click()
    await expect(panel).toHaveAttribute('data-mode', 'terminal')
    await expect(page.getByTestId('terminal-mode')).toHaveAttribute('data-current', 'notes')
    await expect(page.getByTestId('terminal')).toBeVisible()
    await page.getByTestId('terminal-pick').click()
    await expect(page.locator('[data-testid="terminal-option"]')).toHaveText(['notes', 'Dev server'])
    await page.keyboard.press('Escape')
    await shot(page, 'panel-mode-terminal-dark.png')

    // Source control is a mode, with the worktrees at its foot.
    await page.getByTestId('mode-source').click()
    await expect(panel.getByTestId('source-control')).toBeVisible()
    await panel.locator('[data-testid="panel-section"][data-section="worktrees"]').getByTestId('panel-section-toggle').click()
    await expect(panel.getByTestId('overview-worktree')).toHaveCount(2)
    await expect(panel.locator('[data-testid="overview-worktree"][data-branch="bosun/notes"]').getByTestId('worktree-diff')).toHaveText('+2 −0')
    await expect(page.getByTestId('composer')).toBeVisible()
    await shot(page, 'panel-mode-source-dark.png')

    // ⌘1 to ⌘5 pick the modes in icon order; the chat header's toggle hides the panel, ⌘. too.
    await page.keyboard.press('ControlOrMeta+1')
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await page.keyboard.press('ControlOrMeta+3')
    await expect(panel).toHaveAttribute('data-mode', 'files')
    await page.getByTestId('panel-toggle').click()
    await expect(panel).toHaveCount(0)
    await page.getByTestId('panel-toggle').click()
    await expect(panel).toHaveAttribute('data-mode', 'files')
    await page.keyboard.press('ControlOrMeta+.')
    await expect(panel).toHaveCount(0)
    await page.keyboard.press('ControlOrMeta+.')
    await expect(panel).toBeVisible()

    // The expand button gives the panel the whole window; the chat is a strip that brings it back.
    await page.getByTestId('panel-expand').click()
    await expect(panel).toHaveAttribute('data-expanded', 'true')
    await expect(page.getByTestId('chat-strip')).toBeVisible()
    await expect(page.getByTestId('chat')).toBeHidden()
    await shot(page, 'panel-mode-expanded-dark.png')
    await page.getByTestId('chat-strip').click()
    await expect(page.getByTestId('chat')).toBeVisible()
    await page.keyboard.press('ControlOrMeta+Shift+.')
    await expect(panel).toHaveAttribute('data-expanded', 'true')
    await page.keyboard.press('ControlOrMeta+Shift+.')
    await expect(panel).toHaveAttribute('data-expanded', 'false')

    // ---- the mode is remembered per chat ----
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(panel).toHaveAttribute('data-mode', 'files')

    // ---- one width for every mode; the chat keeps 380 px ----
    const width = async (): Promise<number> => Math.round((await panel.boundingBox())?.width ?? 0)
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
    expect(await width()).toBe(420)
    await drag(-180)
    expect(await width()).toBe(600)
    await page.getByTestId('mode-overview').click()
    expect(await width()).toBe(600)
    await drag(900)
    expect(await width()).toBe(300)
    await shot(page, 'panel-mode-overview-300-dark.png')
    await page.getByTestId('mode-files').click()
    expect(await width()).toBe(300)
    await drag(-2000)
    const widest = Number(await page.getByTestId('panel-resize').getAttribute('aria-valuemax'))
    expect(await width()).toBe(widest)
    expect(Math.round((await page.getByTestId('chat').boundingBox())?.width ?? 0)).toBeGreaterThanOrEqual(380)
    await drag(widest - 600)
    expect(await width()).toBe(600)
    await page.getByTestId('mode-overview').click()
    expect(await width()).toBe(600)

    // ---- a group: Overview only, the same skeleton of folds ----
    await page.getByTestId('group-row').click()
    expect(await modes(page)).toEqual(['overview'])
    expect(await folds()).toEqual(['overview', 'members', 'memory', 'danger'])
    await expect(fold('members').getByTestId('group-panel-member')).toHaveCount(2)
    await fold('overview').getByTestId('panel-section-toggle').click()
    await expect(fold('overview').getByTestId('item')).toHaveText('Renew the domain')
    await expect(fold('members')).toHaveAttribute('data-collapsed', 'true')

    // ---- the open fold is remembered per kind of chat ----
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await expect(fold('instructions')).toHaveAttribute('data-collapsed', 'false')
    await page.locator('[data-testid="bot-row"][data-bot="Juno"]').click()
    await expect(fold('instructions')).toHaveAttribute('data-collapsed', 'false')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await page.getByTestId('mode-overview').click()
    await expect(fold('instructions')).toHaveAttribute('data-collapsed', 'true')

    // Loaded again: modes, widths and open folds are as they were left.
    rpc('worker.stop', { id: rpc<{ id: string }[]>('worker.list', {})[0].id })
    await reopen(page)
    const again = page.getByTestId('panel')
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await expect(again.locator('[data-testid="panel-section"][data-section="instructions"]')).toHaveAttribute('data-collapsed', 'false')
    expect(Math.round((await again.boundingBox())?.width ?? 0)).toBe(600)
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(again).toHaveAttribute('data-mode', 'overview')
    await page.getByTestId('mode-files').click()
    expect(Math.round((await again.boundingBox())?.width ?? 0)).toBe(600)
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
