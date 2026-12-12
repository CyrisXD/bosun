import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ROOT, launch, say, shot } from './helpers'

test("a project's Overview: workers, pull requests, run commands, activity and worktrees", async () => {
  // A temp repo with a worktree made by hand and one whose folder is gone. `gh` is a script that
  // prints a recorded answer: nothing here asks GitHub, and nothing is a real project.
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-overview-'))
  const repo = join(tmp, 'harbor')
  execFileSync('git', ['init', '-q', '-b', 'main', repo])
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' }).trim()
  git('config', 'user.name', 'Mira Chen')
  git('config', 'user.email', 'mira@example.invalid')
  git('config', 'commit.gpgsign', 'false')
  writeFileSync(join(repo, '.gitignore'), '.bosun/\n')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'Start the project')
  writeFileSync(join(repo, 'README.md'), '# harbor\n\nA small demo.\n')
  git('commit', '-q', '-am', 'Tune the readme')
  git('worktree', 'add', '-q', '-b', 'feature/export', join(tmp, 'harbor-export'))
  git('worktree', 'add', '-q', '-b', 'old/spike', join(tmp, 'harbor-spike'))
  rmSync(join(tmp, 'harbor-spike'), { recursive: true })
  const gh = join(tmp, 'gh')
  writeFileSync(gh, `#!/bin/sh\nif [ "$1 $2" = "pr list" ]; then cat '${join(ROOT, 'crates/bosund/tests/fixtures/gh_pr_list.json')}'; else exit 1; fi\n`)
  chmodSync(gh, 0o755)

  const t = await launch({ BOSUN_GH: gh })
  try {
    const { page, rpc } = t
    const added = rpc<{ project: { id: string }; bot: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    rpc('project.update', {
      id: added.project.id,
      run_commands: [
        { name: 'Dev server', command: "echo 'Local: http://localhost:4321/'; sleep 300" },
        { name: 'Tests', command: "echo '3 passed'" },
      ],
    })
    rpc('item.add', { bot_id: added.bot.id, title: 'Cut the release', status: 'in_progress' })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await say(page, '[[do:worker_start {"name":"search","task":"Add a search box to the header. [[write:search.ts one]] [[commit:Add a search box]] [[sleep:60000]]"}]]')
    await expect(page.getByTestId('panel-worker')).toContainText('bosun/search')
    await page.getByTestId('tab-overview').click()
    const overview = page.getByTestId('project-overview')

    // ---- workers: task, branch, state, diff stat and actions ----
    const worker = overview.locator('[data-testid="overview-worker"][data-name="search"]')
    await expect(worker).toHaveAttribute('data-status', 'working')
    await expect(worker).toContainText('bosun/search')
    await expect(worker.getByTestId('overview-worker-task')).toContainText('Add a search box to the header.')
    await expect(worker.getByTestId('overview-worker-diff')).toContainText('+1')
    for (const action of ['overview-terminal', 'overview-review', 'overview-message', 'overview-stop']) await expect(worker.getByTestId(action)).toBeVisible()

    // ---- pull requests, from the recorded answer ----
    const pull = (n: number) => overview.locator(`[data-testid="pull"][data-number="${n}"]`)
    await expect(overview.getByTestId('pull')).toHaveCount(3)
    await expect(pull(42)).toContainText('Add a search box')
    await expect(pull(42)).toContainText('worker search')
    await expect(pull(42).getByTestId('pull-checks')).toHaveText('Checks pass')
    await expect(pull(42).getByTestId('pull-review')).toHaveText('Approved')
    await expect(pull(41)).toContainText('Draft')
    await expect(pull(41).getByTestId('pull-conflicts')).toBeVisible()
    await expect(pull(41).getByTestId('pull-checks')).toHaveText('Checks fail')
    await expect(pull(40).getByTestId('pull-checks')).toHaveCount(0)
    await pull(42).getByTestId('pull-row').click()
    await expect(pull(42).getByTestId('pull-check')).toHaveCount(3)
    await expect(pull(42).getByTestId('pull-open')).toBeVisible()
    await overview.getByTestId('pulls-refresh').click()
    await expect(overview.getByTestId('pull')).toHaveCount(3)

    // ---- run commands: start, the log, the port it opened, stop ----
    const command = (name: string) => overview.locator(`[data-testid="command"][data-name="${name}"]`)
    await expect(command('Dev server').getByTestId('command-status')).toHaveText('Not started')
    await command('Dev server').getByTestId('command-start').click()
    await expect(command('Dev server')).toHaveAttribute('data-status', 'running')
    await expect(command('Dev server').getByTestId('command-log')).toContainText('Local: http://localhost:4321/')
    await expect(command('Dev server').getByTestId('command-port')).toHaveText('localhost:4321')

    // ---- activity and worktrees ----
    const activity = overview.getByTestId('overview-activity')
    await expect(activity.filter({ hasText: 'Worker search started' })).toHaveCount(1)
    await expect(activity.filter({ hasText: 'Tune the readme' })).toHaveCount(1)
    await expect(overview.getByTestId('overview-item')).toContainText('Cut the release')
    const tree = (branch: string) => overview.locator(`[data-testid="overview-worktree"][data-branch="${branch}"]`)
    await expect(overview.getByTestId('overview-worktree')).toHaveCount(4)
    await expect(tree('main')).toContainText('Project folder')
    await expect(tree('feature/export')).toContainText('Not made by Bosun')
    await expect(tree('bosun/search')).toContainText('Worker search')
    await expect(tree('old/spike')).toContainText('its folder is gone')
    await shot(page, 'm14-overview.png')
    // The same in the light theme.
    await page.evaluate(() => (document.documentElement.dataset.theme = 'light'))
    await page.waitForTimeout(400)
    await shot(page, 'panel-light-overview.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'dark'))

    // The chat's right panel shows the same command running, and can stop it.
    await page.getByTestId('tab-chat').click()
    const inPanel = page.locator('[data-testid="panel-command"]').filter({ hasText: 'Dev server' })
    await expect(inPanel).toHaveAttribute('data-status', 'running')
    await inPanel.getByTestId('panel-command-stop').click()
    await expect(inPanel).toHaveAttribute('data-status', 'stopped')
    await page.getByTestId('tab-overview').click()
    await expect(command('Dev server')).toHaveAttribute('data-status', 'stopped')
    // Started again from the page, then stopped there.
    await command('Dev server').getByTestId('command-start').click()
    await expect(command('Dev server')).toHaveAttribute('data-status', 'running')
    await command('Dev server').getByTestId('command-stop').click()
    await expect(command('Dev server')).toHaveAttribute('data-status', 'stopped')
    await expect(command('Dev server').getByTestId('command-port')).toHaveCount(0)
    // A command that ends by itself shows its output and stands as stopped.
    await command('Tests').getByTestId('command-start').click()
    await expect(command('Tests')).toHaveAttribute('data-status', 'stopped')
    await command('Tests').getByTestId('command-log-toggle').click()
    await expect(command('Tests').getByTestId('command-log')).toContainText('3 passed')

    // ---- pruning asks first, then forgets only the worktree whose folder is gone ----
    await overview.getByTestId('worktrees-prune').click()
    await expect(overview.getByTestId('worktrees-prune')).toContainText('Forget 1 whose folder is gone?')
    await overview.getByTestId('worktrees-prune').click()
    await expect(overview.getByTestId('overview-worktree')).toHaveCount(3)
    await expect(tree('old/spike')).toHaveCount(0)
    expect(git('branch', '--list', 'old/spike')).toContain('old/spike')

    // ---- worker actions: a message, stop, then remove its worktree after asking ----
    await worker.getByTestId('overview-message').click()
    await worker.getByTestId('overview-message-text').fill('Keep the box small.')
    await worker.getByTestId('overview-message-send').click()
    await expect(worker.getByTestId('overview-message-text')).toHaveCount(0)
    await expect(overview.getByTestId('overview-error')).toHaveCount(0)
    await worker.getByTestId('overview-stop').click()
    await expect(worker).not.toHaveAttribute('data-status', 'working')
    await worker.getByTestId('overview-remove').click()
    await expect(worker.getByTestId('overview-remove')).toContainText('Remove its worktree and branch?')
    await worker.getByTestId('overview-remove').click()
    await expect(tree('bosun/search')).toHaveCount(0)
    await expect(worker.getByTestId('overview-remove')).toHaveCount(0)
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
