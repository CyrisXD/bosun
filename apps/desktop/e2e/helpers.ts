import { type ElectronApplication, type Page, _electron as electron } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

export const ROOT = join(import.meta.dirname, '../../..')
export const SHOTS = join(ROOT, 'docs/screenshots')
const BIN = join(ROOT, 'target/debug')

export interface Launched {
  app: ElectronApplication
  page: Page
  home: string
  /** Milliseconds from process start to the first usable screen. */
  coldStartMs: number
  /** Call the daemon the app started. */
  rpc: <T>(method: string, params?: unknown) => T
  close: () => Promise<void>
  /** Quit the app and start it again on the same home, as the owner would. */
  restart: () => Promise<Launched>
}

/** Start the app against a fresh home and the fake agent. Nothing touches the owner's real data. */
export async function launch(extraEnv: Record<string, string> = {}, sameHome?: string): Promise<Launched> {
  const home = sameHome ?? mkdtempSync(join(tmpdir(), 'bosun-e2e-'))
  // Never the real gh: a stand-in with no open pull requests (a test that wants some brings one).
  const gh = join(home, 'gh')
  writeFileSync(gh, '#!/bin/sh\nif [ "$1 $2" = "pr list" ]; then echo "[]"; else exit 1; fi\n')
  chmodSync(gh, 0o755)
  const env = {
    ...(process.env as Record<string, string>),
    BOSUN_E2E: '1',
    BOSUN_HOME: join(home, 'home'),
    BOSUN_PORT: '0',
    BOSUN_BIN: join(BIN, 'bosund'),
    BOSUN_FAKE_HARNESS: join(BIN, 'bosun-fake-harness'),
    // The agents' own model lists come from stand-ins too: no real CLI runs in a test.
    BOSUN_CLAUDE: join(BIN, 'bosun-fake-harness'),
    BOSUN_PI: join(BIN, 'bosun-fake-harness'),
    BOSUN_CODEX: join(BIN, 'bosun-fake-codex'),
    BOSUN_FAKE_STATE: join(home, 'fake'),
    BOSUN_DEFAULT_HARNESS: 'fake',
    BOSUN_FAKE_SCENES: '1',
    // Never the real Keychain in tests.
    BOSUN_VAULT_KEY: 'file',
    BOSUN_HOST_NAME: 'Studio',
    // Never the network in tests, and no save dialogs.
    BOSUN_PRICE_URL: 'off',
    // Sign-ins never open the owner's browser.
    BOSUN_OPEN: 'off',
    BOSUN_SAVE_DIR: join(home, 'saved'),
    // No real tailscale, route or ipconfig: a test that needs addresses brings its own.
    BOSUN_NET_BIN: join(home, 'no-net'),
    // Suggestions look in an empty home and never ask gh: a test that wants some brings a home.
    BOSUN_SUGGEST_HOME: join(home, 'no-home'),
    // No real Ollama, Splash or LM Studio: a test that wants one brings a stand-in.
    BOSUN_LOCAL_MODELS: 'off',
    // Never the real OpenRouter: a test that signs in brings a stand-in.
    BOSUN_OPENROUTER_URL: 'http://127.0.0.1:9',
    // Never npm for the agents' latest versions, and never a real install: a test brings its own.
    BOSUN_NPM_REGISTRY: 'off',
    BOSUN_AGENT_INSTALLER: join(home, 'no-installer'),
    // Never the owner's own Claude Code or Codex sign-in: the Agents page would show it.
    CLAUDE_CONFIG_DIR: join(home, 'claude-own'),
    CODEX_HOME: join(home, 'codex-own'),
    BOSUN_GH: gh,
    ...extraEnv,
  }
  delete (env as Record<string, string | undefined>).BOSUN_URL
  delete (env as Record<string, string | undefined>).BOSUN_TOKEN
  delete (env as Record<string, string | undefined>).BOSUN_DEMO
  const app = await electron.launch({
    args: [join(import.meta.dirname, '../out/main/index.js'), `--user-data-dir=${join(home, 'electron')}`],
    env,
  })
  const page = await app.firstWindow()
  await page.waitForSelector('[data-ready="1"]')
  const started = await page.evaluate(() => window.bosunShell.started())
  const coldStartMs = Date.now() - started
  const rpc = <T>(method: string, params: unknown = {}): T =>
    JSON.parse(execFileSync(join(BIN, 'bosun'), ['--home', env.BOSUN_HOME, 'rpc', method, JSON.stringify(params)], { encoding: 'utf8' })) as T
  // The list shows one section at a time. Most tests are about what is in it, so a new home keeps
  // everything in one section (a layout an owner can have too); tests of sections ask for the
  // starting layout with BOSUN_E2E_SECTIONS=default.
  if (!sameHome && extraEnv.BOSUN_E2E_SECTIONS !== 'default') {
    rpc('side.set', { rev: 0, sections: [{ id: 's_all', name: 'All', icon: 'layers', kinds: ['project', 'bot', 'automation', 'group'] }], folders: [], places: [], order: [] })
  }
  return {
    app,
    page,
    home,
    coldStartMs,
    rpc,
    close: async () => {
      await app.close()
      rmSync(home, { recursive: true, force: true })
    },
    restart: async () => {
      await app.close()
      return launch(extraEnv, home)
    },
  }
}

/** Show a mode of the right panel (Overview, Browser, Files, Source control, Terminal, Computer). */
export async function openMode(page: Page, mode: string): Promise<void> {
  const panel = page.getByTestId('panel')
  if ((await panel.count()) && (await panel.getAttribute('data-mode')) === mode) return
  await page.getByTestId(`mode-${mode}`).click()
  await panel.and(page.locator(`[data-mode="${mode}"]`)).waitFor()
}

/** Open a fold of the panel's Overview (a settings part or a list), leaving it open if it is. */
export async function openSection(page: Page, id: string): Promise<void> {
  await openMode(page, 'overview')
  const fold = page.locator(`[data-testid="panel-section"][data-section="${id}"]`)
  await fold.waitFor()
  if ((await fold.getAttribute('data-collapsed')) === 'true') await fold.getByTestId('panel-section-toggle').click()
  await fold.getByTestId('fold-body').waitFor()
}

/** Open the panel header's in-place edit (the name and the colour under the face). */
export async function openHeroEdit(page: Page): Promise<void> {
  await openMode(page, 'overview')
  const hero = page.getByTestId('panel-hero')
  await hero.waitFor()
  if (!(await page.getByTestId('hero-edit-panel').count())) {
    await hero.hover()
    await page.getByTestId('hero-edit').click()
  }
  await page.getByTestId('hero-edit-panel').waitFor()
}

/** Screenshots are only written on request, so a plain test run leaves the repo clean. */
export async function shot(page: Page, name: string): Promise<void> {
  if (process.env.BOSUN_SHOTS) await page.screenshot({ path: join(SHOTS, name) })
}

export async function say(page: Page, text: string): Promise<void> {
  await page.getByTestId('composer').fill(text)
  await page.getByTestId('composer').press('Enter')
}
