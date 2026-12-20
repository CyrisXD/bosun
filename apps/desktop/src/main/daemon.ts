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

/** Connect to the running local daemon or start one, then return its address and token. With
 * `demo`, the demo daemon instead: it seeds its own sample data and never touches the owner's. */
export function ensureLocalDaemon(appPath: string, resourcesPath: string, demo = false): Promise<LocalHost> {
  // A reload while a daemon is still starting (the demo seeds for a few seconds) waits for
  // that start instead of spawning a second daemon.
  const key = demo ? 'demo' : 'own'
  const pending = starting.get(key)
  if (pending) return pending
  if (demo) demoUsed = true
  const p = startLocalDaemon(appPath, resourcesPath, demo).finally(() => starting.delete(key))
  starting.set(key, p)
  return p
}

const starting = new Map<string, Promise<LocalHost>>()
/** Did this app run the demo? Then quitting stops it, so the next demo starts fresh. */
let demoUsed = false

export function demoWasUsed(): boolean {
  return demoUsed
}

async function startLocalDaemon(appPath: string, resourcesPath: string, demo: boolean): Promise<LocalHost> {
  if (!demo && process.env.BOSUN_URL && process.env.BOSUN_TOKEN) {
    return { url: process.env.BOSUN_URL, token: process.env.BOSUN_TOKEN }
  }
  const home = demo ? demoHome() : bosunHome()
  const running = readEndpoint(home)
  if (running && (await healthy(running.port))) return found(running, demo)
  const bin = daemonBinary(appPath, resourcesPath)
  if (!bin) throw new Error('Could not find the bosund binary. Build it with `cargo build -p bosund`.')
  if (demo) rmSync(`${demoHome()}-error.log`, { force: true })
  const env: Record<string, string | undefined> = { ...process.env, ...(demo ? demoEnv(bin) : { BOSUN_HOME: home }) }
  // The owner's daemon is never a demo, whatever the shell that started the app set.
  if (!demo) delete env.BOSUN_DEMO
  // Detached: the daemon outlives the app, so bots keep working with the window closed.
  const started = spawn(bin, [], { detached: true, stdio: 'ignore', env })
  started.unref()
  // Only the owner's daemon is remembered here; the demo one is found by its endpoint file.
  if (!demo) child = started
  const pid = started.pid
  let gone = false
  started.once('exit', () => (gone = true))
  for (let i = 0; i < 100; i++) {
    await new Promise((r) => setTimeout(r, 100))
    const ep = readEndpoint(home)
    // Ours, or, when ours gave way to one that had the port first (the start-at-login service
    // bringing its own back), that one.
    if (ep && (ep.pid === pid || gone) && (await healthy(ep.port))) return found(ep, demo)
  }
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
export async function stopDemoDaemon(): Promise<void> {
  const running = readEndpoint(demoHome())
  // Only a daemon that answers on the port it wrote: a stale file may name a pid reused since.
  if (!running?.pid || !(await healthy(running.port))) return
  try {
    process.kill(running.pid)
  } catch {
    return
  }
  for (let i = 0; i < 50 && (await healthy(running.port)); i++) await new Promise((r) => setTimeout(r, 100))
}

/** Stop this Mac's daemon, whoever started it, and wait until it is gone. The next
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
