import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openMode, themedShot } from './helpers'

function gitIn(dir: string): (...args: string[]) => string {
  return (...args) => execFileSync('git', ['-C', dir, ...args], { encoding: 'utf8' }).trim()
}

test('source control: fetch and pull, a rebase and a merge that stop on conflicts, settled or cancelled', async () => {
  // A temp repo, a bare "remote" beside it, and a second clone that plays someone else.
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-sync-'))
  const repo = join(tmp, 'harbor')
  const remote = join(tmp, 'remote.git')
  const other = join(tmp, 'other')
  mkdirSync(repo)
  const mine = gitIn(repo)
  const identity = (git: (...a: string[]) => string, name: string): void => {
    git('config', 'user.name', name)
    git('config', 'user.email', `${name.toLowerCase()}@example.invalid`)
    git('config', 'commit.gpgsign', 'false')
  }
  mine('init', '-q', '-b', 'main')
  identity(mine, 'Mira')
  writeFileSync(join(repo, 'README.md'), '# harbor\n\nA small demo.\n')
  writeFileSync(join(repo, 'app.ts'), 'export const port = 3000\n')
  writeFileSync(join(repo, '.gitignore'), '.bosun/\n')
  mine('add', '-A')
  mine('commit', '-q', '-m', 'Start the project')
  execFileSync('git', ['init', '-q', '--bare', '-b', 'main', remote])
  mine('remote', 'add', 'origin', remote)
  mine('push', '-q', '-u', 'origin', 'main')
  execFileSync('git', ['clone', '-q', remote, other])
  const theirs = gitIn(other)
  identity(theirs, 'Noor')
  const theyPush = (file: string, text: string, message: string): void => {
    writeFileSync(join(other, file), text)
    theirs('add', '-A')
    theirs('commit', '-q', '-m', message)
    theirs('push', '-q')
  }
  const iCommit = (file: string, text: string, message: string): void => {
    writeFileSync(join(repo, file), text)
    mine('add', '-A')
    mine('commit', '-q', '-m', message)
  }

  const t = await launch()
  try {
    const { page, rpc } = t
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openMode(page, 'source')
    const sync = page.getByTestId('sync-state')
    const conflict = (path: string) => page.locator(`[data-testid="change-row"][data-path="${path}"][data-area="conflicts"]`)
    const op = page.getByTestId('git-op')

    // ---- fetch shows what is new; a plain pull brings it in without a question ----
    await expect(sync).toHaveText('origin/main · up to date')
    await expect(page.getByTestId('git-push')).toBeDisabled()
    theyPush('NOTES.md', 'notes\n', 'Add notes')
    await page.getByTestId('git-fetch').click()
    await expect(sync).toHaveText('origin/main · 1 behind')
    await page.getByTestId('git-pull').click()
    await expect(page.getByTestId('source-note')).toHaveText('Pulled 1 commit.')
    await expect(sync).toHaveText('origin/main · up to date')
    await expect(page.getByTestId('commit-subject').first()).toHaveText('Add notes')

    // ---- both sides have new commits: pull asks how; a rebase stops on the file both changed ----
    theyPush('README.md', '# harbor\n\nA small demo, by Noor.\n', 'Sign the readme')
    iCommit('README.md', '# harbor\n\nA small demo of Bosun.\n', 'Name Bosun')
    await page.getByTestId('git-fetch').click()
    await expect(sync).toHaveText('origin/main · 1 behind, 1 ahead')
    await page.getByTestId('git-pull').click()
    await expect(page.getByTestId('pull-how')).toBeVisible()
    await page.getByTestId('pull-rebase').click()
    await expect(op).toHaveAttribute('data-kind', 'rebase')
    await expect(page.getByTestId('git-op-title')).toHaveText('Rebasing main onto origin/main')
    await expect(op).toContainText('1 file is in conflict')
    await expect(page.getByTestId('git-op-continue')).toBeDisabled()
    // No commit box, no sync row and no branch switch until it is finished or cancelled.
    await expect(page.getByTestId('commit-message')).toHaveCount(0)
    await expect(page.getByTestId('sync')).toHaveCount(0)
    await expect(page.getByTestId('branch-select')).toBeDisabled()
    await expect(page.getByTestId('branch-select')).toHaveValue('main')
    await expect(conflict('README.md')).toHaveAttribute('data-letter', 'U')
    // The file opens in the diff, with git's markers in it.
    await conflict('README.md').locator('button').first().click()
    await expect(page.getByTestId('diff-view')).toHaveAttribute('data-kind', 'worktree')
    await expect(page.getByTestId('diff-view')).toContainText('<<<<<<<')
    await themedShot(page, 'source-conflict')
    // One side taken whole from the row's menu. In a rebase the commit being moved is "theirs".
    await conflict('README.md').click({ button: 'right' })
    await expect(page.locator('[data-menu="conflict-ours"]')).toHaveText('Use the version from origin/main')
    await page.locator('[data-menu="conflict-theirs"]').click()
    await expect(page.getByTestId('conflicts-list')).toHaveCount(0)
    await expect(op).toHaveAttribute('data-conflicts', '0')
    await page.getByTestId('git-op-continue').click()
    await expect(op).toHaveCount(0)
    await expect(page.getByTestId('source-note')).toHaveText('The rebase is finished.')
    await expect(sync).toHaveText('origin/main · 1 ahead')
    expect(readFileSync(join(repo, 'README.md'), 'utf8')).toBe('# harbor\n\nA small demo of Bosun.\n')
    expect(mine('log', '--format=%s', '-2')).toBe('Name Bosun\nSign the readme')
    // Push asks first, then the branch is level.
    await page.getByTestId('git-push').click()
    await page.getByTestId('push-go').click()
    await expect(sync).toHaveText('origin/main · up to date')
    expect(gitIn(remote)('log', '-1', '--format=%s', 'main')).toBe('Name Bosun')

    // ---- merge a branch that changed the same line: cancelled once, then settled by hand ----
    mine('switch', '-q', '-c', 'feature/port')
    iCommit('app.ts', 'export const port = 8080\n', 'Serve on 8080')
    mine('switch', '-q', 'main')
    iCommit('app.ts', 'export const port = 4000\n', 'Serve on 4000')
    const tip = mine('rev-parse', 'HEAD')
    await page.getByTestId('branch-join').click()
    await page.getByTestId('join-branch').selectOption('feature/port')
    await page.getByTestId('join-merge').click()
    await expect(page.getByTestId('git-op-title')).toHaveText('Merging feature/port into main')
    await expect(conflict('app.ts')).toBeVisible()
    await page.getByTestId('git-op-abort').click()
    await expect(page.getByTestId('git-op-sure')).toContainText('goes back to where it was')
    await page.getByTestId('git-op-abort-yes').click()
    await expect(op).toHaveCount(0)
    await expect(page.getByTestId('changes-clean')).toBeVisible()
    expect(mine('rev-parse', 'HEAD')).toBe(tip)

    // Again, from the history: right-click the branch's commit. The file is fixed and marked.
    await page.locator('[data-testid="commit-row"]').filter({ hasText: 'Serve on 8080' }).click({ button: 'right' })
    await expect(page.locator('[data-menu="commit-rebase"]')).toHaveText('Rebase main onto feature/port')
    await page.locator('[data-menu="commit-merge"]').click()
    await expect(op).toHaveAttribute('data-kind', 'merge')
    writeFileSync(join(repo, 'app.ts'), 'export const port = Number(process.env.PORT ?? 8080)\n')
    await conflict('app.ts').hover()
    await conflict('app.ts').getByTestId('conflict-resolve').click()
    await expect(op).toContainText('Nothing is in conflict')
    await page.getByTestId('git-op-continue').click()
    await expect(op).toHaveCount(0)
    await expect(page.getByTestId('commit-subject').first()).toContainText("Merge branch 'feature/port'")
    expect(mine('log', '-1', '--format=%p').split(' ')).toHaveLength(2)
    await expect(page.getByTestId('commit-message')).toBeVisible()

    // Merging it again has nothing to do, and says so.
    await page.getByTestId('branch-join').click()
    await page.getByTestId('join-branch').selectOption('feature/port')
    await page.getByTestId('join-merge').click()
    await expect(page.getByTestId('source-note')).toHaveText('Already up to date.')
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
