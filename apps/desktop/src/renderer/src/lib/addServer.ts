// "Add a server" (Settings › Hosts): a guided flow. Machine → Connect (the check over SSH, host
// key and sign-in recovery in place) → How it runs (method, network, port) → Review → Install →
// Done. The work runs in this computer's daemon (`server.*`); this keeps the flow's state outside the
// component, so leaving Settings mid-install and coming back shows where it is, the choices stay
// when going back, and the pairing still happens.
import type { Server, ServerAlternatives, ServerCheck, ServerJob, ServerMachine } from '@bosun/client'
import { reactive } from 'vue'
import { app, onChanged, pairHost } from '../store'

export type Stage = 'closed' | 'machine' | 'connect' | 'method' | 'review' | 'installing' | 'done'

/** The steps the header shows; installing and done share the last. */
export const STEPS: { stage: Stage; label: string }[] = [
  { stage: 'machine', label: 'Machine' },
  { stage: 'connect', label: 'Connect' },
  { stage: 'method', label: 'How it runs' },
  { stage: 'review', label: 'Review' },
  { stage: 'installing', label: 'Install' },
]

export const flow = reactive({
  stage: 'closed' as Stage,
  machines: null as ServerMachine[] | null,
  target: '',
  /** The check on Connect: what is there, and the ways it can run. */
  check: null as ServerCheck | null,
  checking: false,
  /** The check again with the owner's choices, for Review. */
  review: null as ServerCheck | null,
  reviewing: false,
  method: '',
  network: '',
  port: 7717,
  linger: false,
  job: null as ServerJob | null,
  error: '',
  /** The machine refused this computer's key: other ways in. */
  refused: null as ServerAlternatives | null,
  /** The app's key for the host once it is paired. */
  hostKey: '',
  /** Servers this computer installed (to offer "Stop and remove from server"). */
  servers: [] as Server[],
  /** The target's host key, when this computer does not know it yet: shown so the owner can trust it. */
  unknownKey: null as HostKey | null,
  /** Closed while installing: the install and the pairing go on; Settings shows a line to reopen. */
  hidden: false,
})

export interface HostKey {
  host: string
  port: number
  key_type: string
  fingerprint: string
}

const local = () => app.hosts.find((h) => h.local) ?? null

export async function loadServers(): Promise<void> {
  flow.servers = (await local()?.client.call('server.list').catch(() => null)) ?? []
}

const fresh = { check: null, review: null, job: null, error: '', hostKey: '', unknownKey: null, refused: null, hidden: false, checking: false, reviewing: false }

export function openFlow(): void {
  if (flow.stage === 'installing') {
    flow.hidden = false
    return
  }
  Object.assign(flow, fresh, { stage: 'machine', method: '', network: '', port: 7717, linger: false })
  void local()
    ?.client.call('server.targets')
    .then((t) => (flow.machines = t.machines))
    .catch(() => (flow.machines = []))
}

export function closeFlow(): void {
  if (flow.stage === 'installing' && flow.job?.state === 'running') {
    flow.hidden = true
    return
  }
  Object.assign(flow, fresh, { stage: 'closed', target: '' })
}

/** Go to an earlier step; everything chosen stays. */
export function goTo(stage: Stage): void {
  const at = STEPS.findIndex((s) => s.stage === flow.stage)
  const to = STEPS.findIndex((s) => s.stage === stage)
  if (to < 0 || to >= at || flow.stage === 'installing' || flow.stage === 'done') return
  flow.error = ''
  flow.stage = stage
}

/** Stop the running install. What it already did there stays until installing again or removing. */
export async function cancelInstall(): Promise<void> {
  if (!flow.job) return
  await local()?.client.call('server.cancel', { id: flow.job.id }).catch(() => undefined)
}

/** The same rule the daemon applies, so a typo is caught before anything runs. */
export const validTarget = (t: string): boolean => /^[A-Za-z0-9._@:-]+$/.test(t) && !t.startsWith('-') && (t.match(/@/g)?.length ?? 0) <= 1

/** Pick a machine. Another machine than before drops what the last check chose. */
export function pickTarget(target: string): void {
  const t = target.trim()
  if (t !== flow.target) Object.assign(flow, { check: null, review: null, method: '', network: '', linger: false })
  flow.target = t
}

/** Connect: check the machine over SSH. A refused key or an unknown host key is handled in place. */
export async function connect(target = flow.target): Promise<void> {
  const l = local()
  if (!l) return
  pickTarget(target)
  flow.error = ''
  flow.refused = null
  flow.unknownKey = null
  flow.check = null
  flow.stage = 'connect'
  if (!validTarget(flow.target)) {
    flow.error = 'Use a name from your SSH config, a host name or user@host.'
    return
  }
  flow.checking = true
  try {
    const c = await l.client.call('server.check', { target: flow.target, port: flow.port })
    flow.check = c
    // Keep earlier choices that are still possible; else the recommended ones.
    const m = c.methods.find((x) => x.id === flow.method && x.available)
    flow.method = m ? m.id : c.method
    const n = c.networks.find((x) => x.id === flow.network && x.available)
    flow.network = n ? n.id : c.network
  } catch (e) {
    flow.error = (e as Error).message
    if (flow.error.includes('does not know')) {
      flow.unknownKey = await l.client.call('server.hostkey', { target: flow.target }).catch(() => null)
    } else if (flow.error.includes("did not accept this computer's SSH key")) {
      flow.refused = await l.client.call('server.alternatives', { target: flow.target }).catch(() => null)
    }
  } finally {
    flow.checking = false
  }
}

/** Add the shown key to ~/.ssh/known_hosts (only if the host still shows it), then check again. */
export async function trustKey(): Promise<void> {
  const l = local()
  const key = flow.unknownKey
  if (!l || !key) return
  try {
    await l.client.call('server.trust_key', { target: flow.target, fingerprint: key.fingerprint })
  } catch (e) {
    flow.unknownKey = null
    flow.error = (e as Error).message
    return
  }
  await connect()
}

const choice = () => ({
  target: flow.target,
  port: flow.port,
  method: flow.method,
  network: flow.method === 'pair' ? undefined : flow.network,
  keep_running_without_login: flow.method === 'systemd' && flow.linger,
})

/** Review: check again with the choices, for the exact steps and anything in the way (a busy port). */
export async function review(): Promise<void> {
  const l = local()
  if (!l) return
  flow.error = ''
  flow.review = null
  flow.stage = 'review'
  flow.reviewing = true
  try {
    flow.review = await l.client.call('server.check', choice())
  } catch (e) {
    flow.error = (e as Error).message
  } finally {
    flow.reviewing = false
  }
}

export async function install(): Promise<void> {
  const l = local()
  if (!l) return
  flow.error = ''
  try {
    flow.job = await l.client.call('server.install', choice())
    flow.stage = 'installing'
    void follow()
  } catch (e) {
    flow.error = (e as Error).message
  }
}

let pairing = false
/** Read the job again; once its link is ready, take it and add the host like "Add copied host". */
async function follow(): Promise<void> {
  const l = local()
  if (!l || !flow.job || flow.stage !== 'installing') return
  const job = await l.client.call('server.job', { id: flow.job.id }).catch(() => null)
  if (!job) return
  flow.job = job
  if (job.state === 'failed') {
    flow.hidden = false
    return
  }
  if (!job.link_ready || pairing) return
  pairing = true
  try {
    const { link } = await l.client.call('server.take_link', { id: job.id })
    const hostId = job.server?.host_id ?? ''
    try {
      await pairHost(link)
    } catch (e) {
      // Already in the app (installed again, or paired by hand before): that host is the result.
      if (!app.hosts.some((h) => h.info?.id === hostId)) throw e
    }
    flow.hostKey = app.hosts.find((h) => h.info?.id === hostId)?.key ?? `h_${hostId}`
    flow.stage = 'done'
    flow.hidden = false
    void loadServers()
  } catch (e) {
    flow.error = (e as Error).message
  } finally {
    pairing = false
  }
}

onChanged((key, topic) => {
  if (key !== local()?.key) return
  if (topic === 'servers' || topic === '*') {
    void loadServers()
    void follow()
  }
})

/** Stop Bosun on that machine and drop the host from this app. Its data stays unless asked. */
export async function removeServer(server: Server, deleteData: boolean): Promise<void> {
  const l = local()
  if (!l) return
  await l.client.call('server.remove', { id: server.id, delete_data: deleteData })
  await loadServers()
}

/** Drop the record of a server that is gone, without contacting it. */
export async function forgetServer(server: Server): Promise<void> {
  await local()?.client.call('server.forget', { id: server.id })
  await loadServers()
}

/** "3 days ago", for an offline machine. */
export function ago(ms: number, now = Date.now()): string {
  const s = Math.max(0, (now - ms) / 1000)
  const unit = (n: number, w: string) => `${n} ${w}${n === 1 ? '' : 's'} ago`
  if (s < 90) return 'just now'
  if (s < 3600) return unit(Math.round(s / 60), 'minute')
  if (s < 86400 * 1.5) return unit(Math.round(s / 3600), 'hour')
  if (s < 86400 * 45) return unit(Math.round(s / 86400), 'day')
  return unit(Math.round(s / (86400 * 30)), 'month')
}
