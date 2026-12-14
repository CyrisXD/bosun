import { type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, shot, settle } from './helpers'

const APP_TS = `export function greet(name: string): string {
  // Say hello.
  return \`Hello, \${name}\`
}

export const answer = 42
`

/** Type into the open editor through CodeMirror itself (what a person's keys do). */
async function typeAtEnd(page: Page, text: string): Promise<void> {
  await page.locator('[data-testid="editor"]:visible .cm-content').click()
  await page.keyboard.press('Meta+ArrowDown')
  await page.keyboard.type(text)
}

test('files: the tree with .gitignore held, open, edit, save, find by name, and edits made outside', async () => {
  // A temp repo: a folder, an ignored build folder, a file to edit. Nothing here is a real project.
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-files-'))
  const repo = join(tmp, 'harbor')
  mkdirSync(join(repo, 'src/lib'), { recursive: true })
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' }).trim()
  git('init', '-q', '-b', 'main')
  git('config', 'user.name', 'Mira Chen')
  git('config', 'user.email', 'mira@example.invalid')
  git('config', 'commit.gpgsign', 'false')
  writeFileSync(join(repo, '.gitignore'), '.bosun/\ndist/\n')
  writeFileSync(join(repo, 'README.md'), '# harbor\n\nA small demo.\n')
  writeFileSync(join(repo, 'src/app.ts'), APP_TS)
  writeFileSync(join(repo, 'src/lib/format.rs'), 'pub fn format(n: u32) -> String {\n    n.to_string()\n}\n')
  writeFileSync(join(repo, 'package.json'), '{ "name": "harbor", "version": "0.1.0" }\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'Start')
  mkdirSync(join(repo, 'dist'))
  writeFileSync(join(repo, 'dist/bundle.js'), 'built')

  const t = await launch()
  try {
    const { page, rpc } = t
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await page.getByTestId('mode-files').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'files')

    // ---- the tree: folders first, the ignored build folder left out ----
    const rows = page.getByTestId('file-tree').locator('[data-testid="tree-row"]')
    await expect(rows.first()).toHaveAttribute('data-path', 'src')
    await expect(page.locator('[data-testid="tree-row"][data-path="README.md"]')).toBeVisible()
    await expect(page.locator('[data-testid="tree-row"][data-path="dist"]')).toHaveCount(0)
    await page.locator('[data-testid="tree-row"][data-path="src"]').click()
    await page.locator('[data-testid="tree-row"][data-path="src/lib"]').click()
    await expect(page.locator('[data-testid="tree-row"][data-path="src/lib/format.rs"]')).toBeVisible()

    // ---- open a file: a tab, the text in the editor, coloured ----
    await page.locator('[data-testid="tree-row"][data-path="src/app.ts"]').click()
    const tab = page.locator('[data-testid="file-tab"][data-path="src/app.ts"]')
    await expect(tab).toHaveAttribute('aria-selected', 'true')
    const editor = page.locator('[data-testid="editor"][data-path="src/app.ts"]')
    await expect(editor).toContainText('export function greet')
    await expect(editor.locator('.cm-line span').first()).toBeVisible()
    await shot(page, 'files-dark.png')

    // ---- edit: a dirty dot; ⌘S saves to disk and the dot goes ----
    await typeAtEnd(page, '\nexport const added = true\n')
    await expect(tab).toHaveAttribute('data-dirty', 'true')
    await expect(tab.getByTestId('dirty-dot')).toBeVisible()
    await page.keyboard.press('Meta+s')
    await expect(tab).toHaveAttribute('data-dirty', 'false')
    expect(readFileSync(join(repo, 'src/app.ts'), 'utf8')).toContain('export const added = true')

    // ---- a change made outside (a bot, a worker, another editor) shows by itself in a clean tab ----
    writeFileSync(join(repo, 'src/app.ts'), APP_TS.replace('Hello', 'Ahoy'))
    await expect(editor).toContainText('Ahoy')
    await expect(tab).toHaveAttribute('data-dirty', 'false')

    // ---- and asks when the tab has edits: keep mine, or take theirs ----
    await typeAtEnd(page, '// mine\n')
    await expect(tab).toHaveAttribute('data-dirty', 'true')
    writeFileSync(join(repo, 'src/app.ts'), APP_TS.replace('Hello', 'Bonjour'))
    await expect(page.getByTestId('file-outside')).toContainText('Changed by')
    await expect(editor).toContainText('// mine')
    await page.getByTestId('file-reload').click()
    await expect(editor).toContainText('Bonjour')
    await expect(editor).not.toContainText('// mine')
    await typeAtEnd(page, '// mine again\n')
    writeFileSync(join(repo, 'src/app.ts'), APP_TS.replace('Hello', 'Hola'))
    await expect(page.getByTestId('file-outside')).toBeVisible()
    await page.getByTestId('file-keep').click()
    await expect(tab).toHaveAttribute('data-dirty', 'false')
    expect(readFileSync(join(repo, 'src/app.ts'), 'utf8')).toContain('// mine again')

    // ---- ⌘P finds a file by name ----
    await page.keyboard.press('Meta+p')
    await page.getByTestId('file-finder-input').fill('fmtrs')
    await expect(page.getByTestId('file-finder-hit').first()).toContainText('format.rs')
    await page.keyboard.press('Enter')
    await expect(page.locator('[data-testid="file-tab"][data-path="src/lib/format.rs"]')).toHaveAttribute('aria-selected', 'true')
    await expect(page.locator('[data-testid="editor"][data-path="src/lib/format.rs"]')).toContainText('pub fn format')

    // ---- ⌘F in the editor is the editor's own find, not the chat's ----
    await page.locator('[data-testid="editor"][data-path="src/lib/format.rs"] .cm-content').click()
    await page.keyboard.press('Meta+f')
    await expect(page.locator('[data-testid="editor"][data-path="src/lib/format.rs"] .cm-search')).toBeVisible()
    await expect(page.getByTestId('find-bar')).toHaveCount(0)
    await page.keyboard.press('Escape')

    // ---- wide: the tree stands beside the editor ----
    await page.setViewportSize({ width: 1600, height: 900 })
    await page.getByTestId('panel-resize').focus()
    for (let i = 0; i < 30; i++) await page.keyboard.press('ArrowLeft')
    const tree = await page.getByTestId('file-tree').boundingBox()
    const pane = await page.getByTestId('file-pane').boundingBox()
    expect(tree && pane && tree.x + tree.width <= pane.x + 1).toBe(true)
    await shot(page, 'files-wide-dark.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'light'))
    await settle(page, 300)
    await shot(page, 'files-wide-light.png')
    await page.evaluate(() => (document.documentElement.dataset.theme = 'dark'))

    // ---- the mode and its width are remembered for this chat ----
    await page.getByTestId('mode-overview').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'overview')
    await page.getByTestId('mode-files').click()
    await expect(page.locator('[data-testid="file-tab"]')).toHaveCount(2)
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
