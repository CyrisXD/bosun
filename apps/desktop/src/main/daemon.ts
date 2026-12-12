// Find the local daemon, or start it. The app only connects; the daemon owns everything else.
import { type ChildProcess, spawn } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join } from 'node:path'

export interface LocalHost {
  url: string
  token: string
}

let child: ChildProcess | null = null

export function bosunHome(): string {
  return process.env.BOSUN_HOME || join(homedir(), '.bosun')
}

function readEndpoint(home: string): { port: number; pid: number; token: string } | null {
  try {
    const info = JSON.parse(readFileSync(join(home, 'daemon.json'), 'utf8')) as { port: number; pid: number }
    const token = readFileSync(join(home, 'token'), 'utf8').trim()
    return info.port && token ? { port: info.port, pid: info.pid, token } : null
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

/** Where the `bosund` binary is: `BOSUN_BIN`, the packaged resources, or the repo's target dir. */
export function daemonBinary(appPath: string, resourcesPath: string): string | null {
  const candidates = [
    process.env.BOSUN_BIN,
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
export async function ensureLocalDaemon(appPath: string, resourcesPath: string, demo = false): Promise<LocalHost> {
  if (!demo && process.env.BOSUN_URL && process.env.BOSUN_TOKEN) {
    return { url: process.env.BOSUN_URL, token: process.env.BOSUN_TOKEN }
  }
  const home = demo ? demoHome() : bosunHome()
  const running = readEndpoint(home)
  if (running && (await healthy(running.port))) {
    return { url: `ws://127.0.0.1:${running.port}/rpc`, token: running.token }
  }
  const bin = daemonBinary(appPath, resourcesPath)
  if (!bin) throw new Error('Could not find the bosund binary. Build it with `cargo build -p bosund`.')
  const env = demo ? demoEnv(bin) : { BOSUN_HOME: home }
  // Detached: the daemon outlives the app, so bots keep working with the window closed.
  child = spawn(bin, [], { detached: true, stdio: 'ignore', env: { ...process.env, ...env } })
  child.unref()
  const pid = child.pid
  for (let i = 0; i < 100; i++) {
    await new Promise((r) => setTimeout(r, 100))
    const ep = readEndpoint(home)
    if (ep && ep.pid === pid && (await healthy(ep.port))) {
      return { url: `ws://127.0.0.1:${ep.port}/rpc`, token: ep.token }
    }
  }
  throw new Error('The Bosun daemon did not start. See ~/.bosun/logs/bosund.log.')
}

/** Stop the demo daemon, if one runs. Its data goes when the next one starts. */
export async function stopDemoDaemon(): Promise<void> {
  const running = readEndpoint(demoHome())
  if (!running?.pid) return
  try {
    process.kill(running.pid)
  } catch {
    return
  }
  for (let i = 0; i < 50 && (await healthy(running.port)); i++) await new Promise((r) => setTimeout(r, 100))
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
