// Find the local daemon, or start it. The app only connects; the daemon owns everything else.
import { type ChildProcess, spawn } from 'node:child_process'
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join } from 'node:path'
import { APP_VERSION, compareVersions } from './version'

export interface LocalHost {
  url: string
  token: string
  /** The daemon that answers is older than this app (the app was updated while it ran). */
  stale?: { daemon: string; app: string }
}

/** This app's version, as the daemon check sees it. Tests may say another. */
function appVersion(): string {
  return (process.env.BOSUN_E2E && process.env.BOSUN_APP_VERSION) || APP_VERSION
}

let child: ChildProcess | null = null

export function bosunHome(): string {
  return process.env.BOSUN_HOME || join(homedir(), '.bosun')
}

function readEndpoint(home: string): { port: number; pid: number; token: string; version: string } | null {
  try {
    const info = JSON.parse(readFileSync(join(home, 'daemon.json'), 'utf8')) as { port: number; pid: number; version?: string }
    const token = readFileSync(join(home, 'token'), 'utf8').trim()
    return info.port && token ? { port: info.port, pid: info.pid, token, version: info.version ?? '' } : null
  } catch {
    return null
  }
}

async function healthy(port: number): Promise<boolean> {
  try {
    const res = await fetch(`http://127.0.0.1:${port}/health`, { signal: AbortSignal.timeout(800) })
    return res.ok
  } catch {
    return false
  }
}

/** The programs that ship beside the app. */
const SHIPPED = ['bosund', 'bosun', 'bosun-fake-harness']

/** An AppImage is a disk image that goes away when the app quits, but the daemon outlives the
 * app. So its programs are copied to `<home>/bin` and run from there. Copied again when the
 * app's version or the file changed; a running daemon keeps its old file until it restarts. */
function unpackedBinary(resourcesPath: string): string | null {
  const from = join(resourcesPath, 'bosund')
  if (!process.env.APPIMAGE || !existsSync(from)) return null
  const dir = join(bosunHome(), 'bin')
  const mark = join(dir, 'version')
  const want = `${APP_VERSION} ${statSync(from).size}`
  let have = ''
  try {
    have = readFileSync(mark, 'utf8')
  } catch {
    // first run
  }
  if (have !== want || !existsSync(join(dir, 'bosund'))) {
    mkdirSync(dir, { recursive: true })
    for (const name of SHIPPED) {
      if (!existsSync(join(resourcesPath, name))) continue
      // Write beside it, then rename: a program that is running cannot be written over.
      const part = join(dir, `${name}.new`)
      copyFileSync(join(resourcesPath, name), part)
      chmodSync(part, 0o755)
      renameSync(part, join(dir, name))
    }
    writeFileSync(mark, want)
  }
  return join(dir, 'bosund')
}

/** Where the `bosund` binary is: `BOSUN_BIN`, the packaged resources, or the repo's target dir. */
export function daemonBinary(appPath: string, resourcesPath: string): string | null {
  const candidates = [
    process.env.BOSUN_BIN,
    unpackedBinary(resourcesPath),
    join(resourcesPath, 'bosund'),
    join(appPath, '../../target/release/bosund'),
    join(appPath, '../../target/debug/bosund'),
  ]
  return candidates.find((p): p is string => !!p && existsSync(p)) ?? null
}

/** The demo daemon's home: apart from the owner's data, and wiped by the demo daemon each start. */
export function demoHome(): string {
  return join(bosunHome(), 'demo')
}

/** What a demo daemon runs with: every agent is the fake one and nothing reaches the network. */
function demoEnv(bin: string): Record<string, string> {
  const fake = join(dirname(bin), 'bosun-fake-harness')
  if (!existsSync(fake)) throw new Error('Demo mode needs the fake agent. Build it with `cargo build -p bosund`.')
  return {
    BOSUN_HOME: demoHome(),
    BOSUN_DEMO: '1',
    BOSUN_PORT: '0',
    BOSUN_FAKE_HARNESS: fake,
    BOSUN_FAKE_SCENES: '1',
    BOSUN_VAULT_KEY: 'file',
    BOSUN_PRICE_URL: 'off',
    BOSUN_HOST_NAME: 'Studio',
  }
}

/** Which daemon the app shows: the owner's, the demo's (sample data) or a trial's (a fresh home
 * for trying the first run). The last two never touch the owner's data. */
export type Mode = 'own' | 'demo' | 'trial'
/** How Claude Code's stand-in starts out in a trial. */
export type TrialAgent = 'ready' | 'signin' | 'missing'
const TRIAL_AGENTS: readonly string[] = ['ready', 'signin', 'missing']
export const trialAgent = (v: unknown): TrialAgent => (TRIAL_AGENTS.includes(v as string) ? (v as TrialAgent) : 'ready')

/** The trial daemon's home: emptied each time a trial starts. */
export function trialHome(): string {
  return join(bosunHome(), 'trial')
}

/** What a trial daemon runs with: a fresh home, and a stand-in for Claude Code in the state asked for. */
function trialEnv(bin: string, agent: TrialAgent): Record<string, string> {
  const fake = join(dirname(bin), 'bosun-fake-harness')
  if (!existsSync(fake)) throw new Error('Trying the first run needs the stand-in agent. Build it with `cargo build -p bosund`.')
  return {
    BOSUN_HOME: trialHome(),
    BOSUN_TRIAL: agent,
    BOSUN_PORT: '0',
    BOSUN_FAKE_HARNESS: fake,
    // The stand-in's "browser" finishes a sign-in by itself after a moment.
    FAKE_SIGNIN_WAIT_MS: '2500',
  }
}

/** Connect to the running local daemon or start one, then return its address and token. With
 * `demo`, the demo daemon instead: it seeds its own sample data and never touches the owner's.
 * With `trial`, a daemon on an empty home. */
export function ensureLocalDaemon(appPath: string, resourcesPath: string, mode: Mode = 'own', agent: TrialAgent = 'ready'): Promise<LocalHost> {
  // A reload while a daemon is still starting (the demo seeds for a few seconds) waits for
  // that start instead of spawning a second daemon.
  const pending = starting.get(mode)
  if (pending) return pending
  if (mode !== 'own') sideUsed = true
  const p = startLocalDaemon(appPath, resourcesPath, mode, agent).finally(() => starting.delete(mode))
  starting.set(mode, p)
  return p
}

const starting = new Map<string, Promise<LocalHost>>()
/** Did this app run the demo or a trial? Then quitting stops them, so the next starts fresh. */
let sideUsed = false

export function demoWasUsed(): boolean {
  return sideUsed
}

/** A trial is started from nothing once per run of the app (and after `stopTrialDaemon`); a
 * window that only reloads finds the one it had. */
let trialFresh = true

async function startLocalDaemon(appPath: string, resourcesPath: string, mode: Mode, agent: TrialAgent): Promise<LocalHost> {
  const demo = mode !== 'own'
  if (!demo && process.env.BOSUN_URL && process.env.BOSUN_TOKEN) {
    return { url: process.env.BOSUN_URL, token: process.env.BOSUN_TOKEN }
  }
  const home = mode === 'demo' ? demoHome() : mode === 'trial' ? trialHome() : bosunHome()
  if (mode === 'trial' && trialFresh) await stopTrialDaemon()
  const running = readEndpoint(home)
  if (running && (await healthy(running.port))) return found(running, demo)
  const bin = daemonBinary(appPath, resourcesPath)
  if (!bin) throw new Error('Could not find the bosund binary. Build it with `cargo build -p bosund`.')
  if (mode === 'demo') rmSync(`${demoHome()}-error.log`, { force: true })
  if (mode === 'trial') {
    rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
    trialFresh = false
  }
  const env: Record<string, string | undefined> = { ...process.env, ...(mode === 'demo' ? demoEnv(bin) : mode === 'trial' ? trialEnv(bin, agent) : { BOSUN_HOME: home }) }
  // The owner's daemon is never a demo or a trial, whatever the shell that started the app set.
  if (mode !== 'demo') delete env.BOSUN_DEMO
  if (mode !== 'trial') delete env.BOSUN_TRIAL
  // Detached: the daemon outlives the app, so bots keep working with the window closed.
  const started = spawn(bin, [], { detached: true, stdio: 'ignore', env })
  started.unref()
  // Only the owner's daemon is remembered here; the demo one is found by its endpoint file.
  if (!demo) child = started
  const pid = started.pid
  let gone = false
  started.once('exit', () => (gone = true))
  // Thirty seconds while it is still starting: a demo seeds its data before it answers, which
  // takes a few seconds on a quick machine and far longer on a slow or busy one. Three more
  // seconds once it has gone, for the one it gave way to.
  for (let i = 0, after = 0; i < 300 && after < 30; i++) {
    await new Promise((r) => setTimeout(r, 100))
    if (gone) after++
    const ep = readEndpoint(home)
    // Ours, or, when ours gave way to one that had the port first (the start-at-login service
    // bringing its own back), that one.
    if (ep && (ep.pid === pid || gone) && (await healthy(ep.port))) return found(ep, demo)
  }
  if (mode === 'trial') throw new Error(`The trial daemon did not start. See ${join(home, 'logs', 'bosund.log')}.`)
  if (demo) {
    const why = readDemoError()
    throw new Error(`The demo daemon did not start${why ? `: ${why}` : '.'} See ${join(home, 'logs', 'bosund.log')}.`)
  }
  throw new Error('The Bosun daemon did not start. See ~/.bosun/logs/bosund.log.')
}

function found(ep: { port: number; token: string; version: string }, demo: boolean): LocalHost {
  const host: LocalHost = { url: `ws://127.0.0.1:${ep.port}/rpc`, token: ep.token }
  const app = appVersion()
  if (!demo && ep.version && compareVersions(ep.version, app) < 0) host.stale = { daemon: ep.version, app }
  return host
}

/** Why the last demo daemon refused to start, if it said (it writes this before its log exists). */
function readDemoError(): string {
  try {
    return readFileSync(`${demoHome()}-error.log`, 'utf8').trim()
  } catch {
    return ''
  }
}

/** Stop the demo daemon, if one runs. Its data goes when the next one starts. */
export function stopDemoDaemon(): Promise<void> {
  return stopSideDaemon(demoHome())
}

/** Stop the trial daemon, if one runs. The next trial starts from nothing. */
export async function stopTrialDaemon(): Promise<void> {
  trialFresh = true
  await stopSideDaemon(trialHome())
}

async function stopSideDaemon(home: string): Promise<void> {
  const running = readEndpoint(home)
  // Only a daemon that answers on the port it wrote: a stale file may name a pid reused since.
  if (!running?.pid || !(await healthy(running.port))) return
  try {
    process.kill(running.pid)
  } catch {
    return
  }
  for (let i = 0; i < 50 && (await healthy(running.port)); i++) await new Promise((r) => setTimeout(r, 100))
}

/** Stop this computer's daemon, whoever started it, and wait until it is gone. The next
 * `ensureLocalDaemon` starts a fresh one. A daemon the app was pointed at (`BOSUN_URL`) is left
 * alone. Returns whether one was stopped. */
export async function stopLocalDaemon(): Promise<boolean> {
  if (process.env.BOSUN_URL && process.env.BOSUN_TOKEN) return false
  const running = readEndpoint(bosunHome())
  // Only a daemon that answers on the port it wrote: a stale file may name a pid reused since.
  if (!running?.pid || !(await healthy(running.port))) return false
  const kill = (signal: NodeJS.Signals): void => {
    try {
      process.kill(running.pid, signal)
    } catch {
      // already gone
    }
  }
  kill('SIGTERM')
  for (let i = 0; i < 100 && (await healthy(running.port)); i++) await new Promise((r) => setTimeout(r, 100))
  if (await healthy(running.port)) kill('SIGKILL')
  child = null
  return true
}

/** Stop a daemon this app started. Only tests do this; normally the daemon keeps running. */
export function stopOwnDaemon(): void {
  if (child?.pid) {
    try {
      process.kill(child.pid)
    } catch {
      // already gone
    }
  }
}
