import type { Page } from '@playwright/test'
import { type ChildProcess, execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

export const ROOT = join(import.meta.dirname, '../../..')
export const SHOTS = join(ROOT, 'docs/screenshots')
const BIN = join(ROOT, 'target/debug')

export interface Daemon {
  dir: string
  home: string
  rpc: <T>(method: string, params?: unknown) => T
  /** A fresh pairing link. */
  link: () => string
  stop: () => void
}

/** A daemon with its own temp home and the fake agent, as the phone's host. */
export async function daemon(name: string, extraEnv: Record<string, string> = {}): Promise<Daemon> {
  const dir = mkdtempSync(join(tmpdir(), 'bosun-e2e-phone-'))
  const home = join(dir, 'home')
  const child: ChildProcess = spawn(join(BIN, 'bosund'), [], {
    stdio: 'ignore',
    env: {
      ...(process.env as Record<string, string>),
      BOSUN_HOME: home,
      BOSUN_PORT: '0',
      BOSUN_HOST_NAME: name,
      BOSUN_FAKE_HARNESS: join(BIN, 'bosun-fake-harness'),
      BOSUN_FAKE_STATE: join(dir, 'fake'),
      BOSUN_DEFAULT_HARNESS: 'fake',
      BOSUN_FAKE_SCENES: '1',
      BOSUN_VAULT_KEY: 'file',
      BOSUN_PRICE_URL: 'off',
      ...extraEnv,
    },
  })
  for (let i = 0; i < 100 && !existsSync(join(home, 'daemon.json')); i++) await new Promise((r) => setTimeout(r, 100))
  const cli = (args: string[]): string => execFileSync(join(BIN, 'bosun'), ['--home', home, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
  return {
    dir,
    home,
    rpc: <T>(method: string, params: unknown = {}) => JSON.parse(cli(['rpc', method, JSON.stringify(params)])) as T,
    link: () => cli(['pair']).trim(),
    stop: () => {
      child.kill()
      rmSync(dir, { recursive: true, force: true })
    },
  }
}

/** Screenshots are only written on request, so a plain test run leaves the repo clean. */
export async function shot(page: Page, name: string): Promise<void> {
  if (process.env.BOSUN_SHOTS) await page.screenshot({ path: join(SHOTS, name) })
}

export async function say(page: Page, text: string): Promise<void> {
  await page.getByTestId('composer').fill(text)
  await page.getByTestId('send').tap()
}
