import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, say, shot } from './helpers'

interface Project {
  id: string
  name: string
  icon: string
  default_branch: string
  setup_script: string
  env_files: string[]
  run_commands: { name: string; command: string }[]
  fence: boolean
}

test('add a project, meet its manager, use each tab, change settings and remove it', async () => {
  // The repo sits in a code folder of a stand-in home, where the app finds it.
  const home = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-home-')))
  const repo = join(home, 'code', 'harbor')
  mkdirSync(repo, { recursive: true })
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  writeFileSync(join(repo, 'package.json'), JSON.stringify({ scripts: { dev: 'vite', test: 'vitest' } }))
  writeFileSync(join(repo, 'pnpm-lock.yaml'), '')
  writeFileSync(join(repo, '.gitignore'), '.env\n.bosun/\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')
  git('branch', 'release')
  writeFileSync(join(repo, '.env'), 'NAME=harbor\n')
  const plain = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-plain-')))

  const t = await launch({ BOSUN_SUGGEST_HOME: home })
  const { page, rpc } = t
  try {
    // The first thing a new owner can do is add a project.
    await page.getByTestId('empty-new-project').click()
    const dialog = page.getByTestId('new-project-dialog')
    // The empty state behind the dialog is a window drag region. A drag region takes real clicks
    // whatever is drawn over it (Playwright's clicks do not go through the window, so they pass
    // either way): the dialog and its backdrop must be cut out of it.
    const region = (el: Element): string => getComputedStyle(el).getPropertyValue('app-region') || getComputedStyle(el).getPropertyValue('-webkit-app-region')
    expect(await page.getByTestId('empty').evaluate(region)).toBe('drag')
    expect(await page.getByRole('dialog', { name: 'New project' }).evaluate(region)).toBe('no-drag')
    expect(await page.getByRole('dialog', { name: 'New project' }).evaluate((el) => getComputedStyle(el.previousElementSibling!).getPropertyValue('app-region') || getComputedStyle(el.previousElementSibling!).getPropertyValue('-webkit-app-region'))).toBe('no-drag')
    await expect(page.getByTestId('new-project-submit')).toBeDisabled()
    await page.getByTestId('new-project-path').fill('/no/such/folder')
    await expect(page.getByTestId('new-project-problem')).toHaveText('There is no folder there.')
    // A folder without git can be added once the owner asks for a repo.
    await page.getByTestId('new-project-path').fill(plain)
    await expect(page.getByTestId('new-project-init-git')).toBeVisible()
    await expect(page.getByTestId('new-project-submit')).toBeDisabled()
    // The repo is offered: pick it instead of typing its path.
    await page.getByTestId('new-project-path').fill('')
    const found = page.getByTestId('new-project-path-list').locator('[role="option"]')
    await expect(found).toHaveCount(1)
    await expect(found).toContainText('harbor')
    await expect(found).toContainText('~/code/harbor')
    await shot(page, 'new-project-repos.png')
    await found.click()
    await expect(page.getByTestId('new-project-path')).toHaveValue(repo)
    await expect(page.getByTestId('new-project-init-git')).toHaveCount(0)
    await expect(page.getByTestId('new-project-name')).not.toHaveValue('')
    await page.getByTestId('new-project-name').fill('Harbor')
    await dialog.locator('[data-icon="anchor"]').click()
    await dialog.getByRole('radio', { name: 'Blue' }).click()
    await expect(dialog.getByRole('radio', { name: 'Blue' })).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByTestId('new-project-submit')).toBeEnabled()
    await shot(page, 'm10-new-project.png')
    await page.getByTestId('new-project-submit').click()

    // Its manager came with it, is open, and says hello unasked.
    await expect(page.getByTestId('chat-title')).toHaveText('Harbor')
    await expect(page.getByTestId('project-row')).toHaveCount(1)
    await expect(page.getByTestId('bot-row')).toHaveCount(0)
    await expect(page.getByTestId('messages')).toContainText("Hello. I'm the project manager for Harbor.")
    await expect(page.getByTestId('tab-overview')).toHaveAttribute('aria-expanded', 'true')
    const project = rpc<Project[]>('project.list')[0]!
    expect(project).toMatchObject({ name: 'Harbor', icon: 'anchor', default_branch: 'main', fence: true })

    // A personal bot and an automation sit in their own sections; a needs-you item badges the project.
    rpc('bot.create', { name: 'Atlas', colour: '#9a6bff', kind: 'personal' })
    const watch = rpc<{ id: string }>('bot.create', { name: 'Nightwatch', colour: '#2fd9c4', kind: 'automation' })
    rpc('routine.create', { bot_id: watch.id, name: 'Morning', prompt: 'post the plan', triggers: [{ type: 'cron', expr: '0 9 * * *' }] })
    await say(page, 'Track the billing page rollout')
    await expect(page.getByTestId('messages')).toContainText('Tracking it.')
    const pm = rpc<{ id: string; project_id: string | null }[]>('bot.list').find((b) => b.project_id)!
    rpc('item.add', { bot_id: pm.id, title: 'Approve the release plan', status: 'needs_you' })
    await expect(page.getByTestId('needs-badge')).toHaveText('1')
    await expect(page.locator('[data-testid="bot-row"][data-bot="Nightwatch"]').getByTestId('next-run')).toHaveText(/^in /)
    await expect(page.locator('nav h2')).toHaveText(['Projects', 'Bots', 'Automations'])
    await shot(page, 'm10-sidebar.png')

    // Overview: the manager's workers and items.
    await page.getByTestId('tab-overview').click()
    await expect(page.getByTestId('overview-no-workers')).toBeVisible()
    await expect(page.getByTestId('overview-item')).toHaveText([/Approve the release plan/, /the billing page rollout/])
    await page.getByTestId('tab-overview').click()
    await say(page, 'Start a worker to add release notes')
    await expect(page.locator('[data-block="worker"]')).toHaveAttribute('data-status', 'done')
    await page.getByTestId('tab-overview').click()
    await expect(page.getByTestId('overview-worker')).toContainText('bosun/add-release-notes')
    await shot(page, 'm10-project.png')

    await page.getByTestId('tab-source').click()
    await expect(page.getByTestId('source-control')).toBeVisible()

    // Settings: the project, then its manager.
    await page.getByTestId('tab-settings').click()
    await openSection(page, 'project')
    await expect(page.getByTestId('project-path')).toHaveText(repo)
    await page.getByTestId('project-name').fill('Harbor Web')
    await page.getByTestId('project-name').blur()
    await expect(page.getByTestId('chat-title')).toHaveText('Harbor Web')
    await expect(page.locator('[data-testid="project-row"][data-project="Harbor Web"]')).toBeVisible()
    // The branch is picked from the repo's own.
    await page.getByTestId('project-branch').click()
    await expect(page.getByTestId('project-branch-list').locator('[role="option"]')).toHaveText(['main', 'release'])
    await page.getByTestId('project-branch-list').locator('[data-value="release"]').click()
    // The repo says how it sets up, which files a worktree needs and what it runs.
    await expect(page.getByTestId('setup-idea')).toHaveText('pnpm install')
    await page.getByTestId('project-setup').fill('echo ready > setup-ran')
    await page.getByTestId('project-setup').blur()
    await page.getByTestId('file-idea').filter({ hasText: '.env' }).click()
    await expect(page.getByTestId('project-env-files')).toHaveValue('.env')
    await expect(page.getByTestId('file-idea')).toHaveCount(0)
    await page.getByTestId('project-env-files').fill('.env\n.env.local')
    await page.getByTestId('project-env-files').blur()
    await expect(page.getByTestId('command-idea')).toHaveText(['dev', 'test'])
    await page.getByTestId('command-idea').filter({ hasText: 'dev' }).click()
    await expect(page.getByTestId('command-idea')).toHaveText(['test'])
    await page.getByTestId('run-command-name').fill('Dev server')
    await page.getByTestId('run-command-name').blur()
    await page.getByTestId('project-fence').uncheck()
    await page.getByTestId('project-settings').locator('[data-icon="ship"]').click()
    await expect
      .poll(() => rpc<Project[]>('project.list')[0])
      .toMatchObject({
        name: 'Harbor Web', icon: 'ship', default_branch: 'release', setup_script: 'echo ready > setup-ran', env_files: ['.env', '.env.local'],
        run_commands: [{ name: 'Dev server', command: 'pnpm dev' }], fence: false,
      })
    await shot(page, 'm10-settings.png')
    // A path that leaves the project is refused, in words.
    await page.getByTestId('project-env-files').fill('../secrets')
    await page.getByTestId('project-env-files').blur()
    await expect(page.getByTestId('project-error')).toContainText('inside the project')
    // The manager's own settings are sections of the same page; it cannot be deleted on its own.
    await openSection(page, 'instructions')
    const manager = page.getByTestId('bot-settings')
    await manager.getByTestId('instructions-edit').click()
    await page.getByTestId('bot-instructions').fill('Keep STATUS.md true.')
    await page.getByTestId('bot-instructions').blur()
    await page.getByTestId('sheet-close').click()
    await openSection(page, 'approvals')
    await manager.locator('[data-mode="auto"]').click()
    await openSection(page, 'danger')
    await expect.poll(() => rpc<{ instructions: string; approval_mode: string }[]>('bot.list').find((b) => b.instructions === 'Keep STATUS.md true.')?.approval_mode).toBe('auto')
    await expect(page.getByTestId('bot-delete')).toHaveCount(0)

    // A personal bot's settings are a tab of the panel, beside its chat.
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await page.getByTestId('open-bot-settings').click()
    await expect(page.getByTestId('bot-settings-page')).toBeVisible()
    await openSection(page, 'danger')
    await expect(page.getByTestId('bot-delete')).toBeVisible()
    await expect(page.getByTestId('composer')).toBeVisible()
    await expect(page.getByTestId('tab-source')).toHaveCount(0)
    await page.getByTestId('tab-overview').click()
    await expect(page.getByTestId('bot-settings-page')).toHaveCount(0)

    // Remove the project: its manager goes, every file stays, its memory is saved first.
    rpc('memory.write', { bot_id: pm.id, text: 'ships on Fridays\n' })
    await page.locator('[data-testid="project-row"]').click()
    await page.getByTestId('tab-settings').click()
    await openSection(page, 'danger')
    await page.getByTestId('project-delete').click()
    await expect(page.getByTestId('project-delete')).toHaveText('Delete project and manager')
    await page.getByTestId('project-delete').click()
    await expect(page.getByTestId('project-row')).toHaveCount(0)
    await expect(page.getByTestId('bot-row')).toHaveCount(2)
    expect(rpc<Project[]>('project.list')).toHaveLength(0)
    expect(readFileSync(join(repo, 'README.md'), 'utf8')).toBe('# harbor\n')
    expect(existsSync(join(repo, '.bosun/worktrees/add-release-notes'))).toBe(true)
    expect(git('branch', '--list', 'bosun/add-release-notes')).toContain('bosun/add-release-notes')
    const saved = readdirSync(join(repo, '.bosun')).filter((f) => f.startsWith('pm-memory-'))
    expect(saved).toHaveLength(1)
    expect(readFileSync(join(repo, '.bosun', saved[0]!), 'utf8')).toContain('ships on Fridays')
    expect(existsSync(join(plain, '.git'))).toBe(false)
  } finally {
    await t.close()
  }
})
