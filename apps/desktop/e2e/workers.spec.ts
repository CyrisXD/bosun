import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, say, shot } from './helpers'

test('a project bot starts a worker and its terminal streams to the app', async () => {
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-repo-')))
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# demo\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')

  const t = await launch()
  const { page, rpc } = t
  try {
    const project = rpc<{ id: string }>('project.add', { path: repo })
    rpc('bot.create', { name: 'Harbor', colour: '#3d8bff', kind: 'project', project_id: project.id })
    await page.locator('[data-testid="bot-row"][data-bot="Harbor"]').click()

    await say(page, 'Start a worker to add release notes')
    const card = page.locator('[data-block="worker"]')
    await expect(card).toContainText('add release notes')
    await expect(card).toContainText('bosun/add-release-notes')

    // Terminals are off screen until asked for: the chip and the sidebar row lead to them.
    await expect(page.getByTestId('terminal-drawer')).toHaveCount(0)
    await expect(page.getByTestId('worker-row')).toHaveText('add release notes')
    await page.getByTestId('workers-chip').click()
    const terminal = page.getByTestId('terminal')
    await expect(terminal).toHaveAttribute('data-state', 'live')
    const screen = (): Promise<string> =>
      terminal.evaluate((el) => {
        const term = (el as unknown as { term: { rows: number; buffer: { active: { getLine: (y: number) => { translateToString: (trim: boolean) => string } | undefined } } } }).term
        return Array.from({ length: term.rows }, (_, y) => term.buffer.active.getLine(y)?.translateToString(true) ?? '').join('\n')
      })
    await expect.poll(screen).toContain('Working on: add release notes')
    await page.waitForTimeout(150)
    expect((await screen()).split('\n')[0]).toBe('Working on: add release notes')
    await shot(page, 'm4-terminal.png')

    // The worker finishes: card, sidebar and chat all say so, and the work is in the worktree.
    await expect(card).toHaveAttribute('data-status', 'done')
    await expect(page.getByTestId('worker-row')).toHaveCount(0)
    await expect(page.getByTestId('messages')).toContainText('The worker finished')
    expect(git('worktree', 'list')).toContain('add-release-notes')
    await shot(page, 'm4-worker-done.png')

    await page.getByTestId('worker-remove').click()
    await expect.poll(() => git('worktree', 'list')).not.toContain('add-release-notes')
  } finally {
    await t.close()
  }
})
