import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { chmodSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openHeroEdit, openSection, openMode, themedShot } from './helpers'

test('settings: the folds of the Overview, the memory sheet, and the app pages', async () => {
  test.setTimeout(90_000)
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-settings-')))
  execFileSync('git', ['init', '-q', '-b', 'main'], { cwd: repo })
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const deploy = rpc<{ id: string }>('library.skill.write', { name: 'deploy', text: '---\nname: deploy\ndescription: Ship a release: tag, build, upload, announce.\n---\n\n# Deploy\n' })
    rpc('library.skill.write', { name: 'triage', text: '---\nname: triage\ndescription: Sort new issues by how much they hurt.\n---\n\n# Triage\n' })
    rpc('library.toggle', { id: deploy.id, bot_id: atlas.id, on: true })
    rpc('vault.add', { kind: 'api_key', name: 'Echo key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })

    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await openMode(page, 'overview')
    const panel = page.getByTestId('panel')
    const fold = (id: string) => panel.locator(`[data-testid="panel-section"][data-section="${id}"]`)

    // One column of fold cards under Setup and Running, in the agreed order.
    await expect(panel.getByTestId('panel-group-title')).toHaveText(['Setup', 'Running'])
    expect(await panel.locator('[data-testid="panel-section"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-section')))).toEqual([
      'agent', 'instructions', 'memory', 'skills', 'isolation', 'approvals', 'messaging', 'vault', 'routines', 'usage', 'danger',
    ])
    // A folded row says what is inside it, so it rarely needs opening.
    await expect(fold('skills').getByTestId('fold-summary')).toContainText('1')
    await openSection(page, 'skills')
    await expect(page.getByTestId('bot-library-item')).toHaveCount(1)
    await expect(page.locator('[data-testid="bot-library-item"][data-name="deploy"] [data-testid="bot-library-toggle"]')).toBeChecked()
    await themedShot(page, 'settings-narrow-skills')
    // One fold open at a time.
    await openSection(page, 'agent')
    await expect(fold('skills')).toHaveAttribute('data-collapsed', 'true')
    // The header's own edit: the name field and the colour, open in place under the face.
    await openHeroEdit(page)
    await themedShot(page, 'panel-hero-edit')
    await page.getByTestId('hero-edit-done').click()
    await openSection(page, 'approvals')
    await themedShot(page, 'settings-narrow-approvals')

    // Where it runs: three choices in plain words. Sandbox opens its folders and sites; a level
    // this machine can't run is shown with why, and can't be picked.
    await openSection(page, 'isolation')
    const level = (l: string) => page.locator(`[data-testid="isolation-level"][data-level="${l}"]`)
    await expect(level('host')).toHaveAttribute('aria-checked', 'true')
    await expect(level('vm')).toHaveAttribute('aria-disabled', 'true')
    if (process.platform === 'darwin') {
      await level('sandboxed').click()
      await expect(level('sandboxed')).toHaveAttribute('aria-checked', 'true')
      await page.getByTestId('isolation-site-input').fill('https://GitHub.com/x')
      await page.getByTestId('isolation-site-input').press('Enter')
      await expect(page.getByTestId('isolation-site')).toHaveText('github.com')
      await page.getByTestId('isolation-dir-input').fill('~')
      await page.getByTestId('isolation-dir-input').press('Enter')
      await expect(page.getByTestId('isolation-error')).toContainText('change everything')
      await themedShot(page, 'settings-narrow-isolation')
      await openSection(page, 'approvals')
      await expect(fold('isolation').getByTestId('fold-summary')).toHaveText('Sandbox · 1 site')
      await openSection(page, 'isolation')
      await level('host').click()
      await expect(level('host')).toHaveAttribute('aria-checked', 'true')
    }

    // Memory and instructions are long edits: they open in a sheet over the chat.
    await openSection(page, 'memory')
    await page.getByTestId('memory-open').click()
    await expect(page.getByTestId('settings-sheet')).toHaveAttribute('data-sheet', 'Memory')
    await themedShot(page, 'settings-wide-memory')
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('settings-sheet')).toHaveCount(0)

    // Wide: the same column, wider.
    const resize = page.getByTestId('panel-resize')
    for (let i = 0; i < 12; i++) await resize.press('ArrowLeft')
    await openSection(page, 'agent')
    await themedShot(page, 'settings-wide-agent')

    // A project: the project first, then its manager.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openSection(page, 'project')
    await expect(page.getByTestId('project-settings')).toBeVisible()
    await themedShot(page, 'settings-project')

    // The app's own Settings: one title per page, the same rows and switches.
    await page.getByTestId('open-settings').click()
    await expect(page.getByTestId('app-settings-title')).toHaveText('General')
    await expect(page.getByTestId('show-tools')).toHaveClass(/switch/)
    await themedShot(page, 'settings-app-general')
    for (const tab of ['hosts', 'devices', 'vault', 'harnesses', 'engines']) {
      await page.locator(`[data-settings-tab="${tab}"]`).click()
      await expect(page.getByTestId('settings')).toHaveAttribute('data-tab', tab)
      await themedShot(page, `settings-app-${tab}`)
    }
  } finally {
    await t.close()
    rmSync(repo, { recursive: true, force: true })
  }
})

test('settings: image generation installs with one click and goes to an agent', async () => {
  test.setTimeout(60_000)
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-tools-')))
  const bin = join(dir, 'bin')
  const repo = '$HF_HUB_CACHE/models--black-forest-labs--FLUX.2-klein-4B'
  // A fake mflux: the "model" arrives in sparse pieces. After three of four it waits for the test
  // to have seen the progress (the daemon reads the download's size once a second; 15 s at most).
  const go = join(dir, 'go')
  const mflux = `#!/bin/sh
mkdir -p "${repo}/blobs"
for i in 1 2 3; do dd if=/dev/zero of="${repo}/blobs/b$i" bs=1 count=0 seek=4000000000 2>/dev/null; done
n=0; while [ ! -f "${go}" ] && [ $n -lt 150 ]; do sleep 0.1; n=$((n+1)); done
dd if=/dev/zero of="${repo}/blobs/b4" bs=1 count=0 seek=4000000000 2>/dev/null
s="${repo}/snapshots/abc"; mkdir -p "$s/transformer" "$s/text_encoder" "$s/vae" "$s/tokenizer"
for f in transformer/diffusion_pytorch_model.safetensors text_encoder/model.safetensors.index.json text_encoder/model-00001-of-00002.safetensors text_encoder/model-00002-of-00002.safetensors vae/diffusion_pytorch_model.safetensors tokenizer/tokenizer.json; do echo x > "$s/$f"; done
out=""; while [ $# -gt 0 ]; do [ "$1" = "--output" ] && out="$2"; shift; done; echo png > "$out"
`
  writeFileSync(join(dir, 'mflux'), mflux)
  writeFileSync(
    join(dir, 'uv'),
    `#!/bin/sh
case "$1 $2" in
  "tool dir") echo "${bin}" ;;
  "tool list") [ -f "${bin}/mflux-generate-flux2" ] && echo "mflux v0.19.0" ;;
  "tool install") mkdir -p "${bin}"; for p in mflux-generate-flux2 mflux-generate-z-image-turbo; do cp "${dir}/mflux" "${bin}/$p"; chmod +x "${bin}/$p"; done ;;
  "tool uninstall") rm -f "${bin}"/mflux-* ;;
esac
`,
  )
  chmodSync(join(dir, 'uv'), 0o755)
  const t = await launch({ BOSUN_UV: join(dir, 'uv'), HF_HUB_CACHE: join(dir, 'hub'), BOSUN_FREE_DISK: String(2 ** 40) })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    const bot = rpc<{ id: string }>('bot.create', { name: 'Concept Artist', colour: '#f59e0b', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="tools"]').click()
    const tool = page.locator('[data-testid="local-tool"][data-tool="images"]')
    await expect(tool).toHaveAttribute('data-state', 'missing')
    await expect(tool).toContainText('FLUX.2 Klein 4B with mflux · downloads about 16 GB')
    await themedShot(page, 'local-tools-missing')

    await page.getByTestId('local-tool-install').click()
    await expect(page.getByTestId('local-tool-progress')).toContainText('Downloading FLUX.2 Klein 4B')
    await expect(page.getByTestId('local-tool-progress')).toContainText(/[1-9]\d* GB of 16 GB/)
    await themedShot(page, 'local-tools-downloading')
    writeFileSync(go, '')
    await expect(tool).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
    await expect(tool).toContainText('Installed · FLUX.2 Klein 4B · mflux 0.19.0')

    // Who has it is the item's Used by, once: the install card has no bot switches of its own.
    await expect(page.getByTestId('local-tool-bot')).toHaveCount(0)
    await page.getByTestId('library-detail').locator('[data-assign="some"]').click()
    const row = page.locator('[data-testid="used-by-bot"][data-bot="Concept Artist"]')
    await row.locator('input').check()
    const onFor = (): string[] => rpc<{ items: { item: { id: string }; on: boolean }[] }>('bot.library', { bot_id: bot.id }).items.filter((i) => i.on).map((i) => i.item.id)
    await expect.poll(onFor).toContain('tool:images')
    await expect(row.locator('input')).toBeChecked()
    await themedShot(page, 'local-tools-ready')

    // Other models are offered; downloading, switching and deleting them is m21_localtools.rs.
    await expect(page.locator('[data-testid="local-model"][data-model="flux2-klein-4b"]')).toHaveAttribute('data-selected', 'true')
    await expect(page.locator('[data-testid="local-model"][data-model="z-image-turbo"]')).toContainText('Downloads 33 GB · Apache 2.0, free to use')
  } finally {
    await t.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
