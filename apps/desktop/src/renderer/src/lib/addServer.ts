// "Add a server" (Settings › Hosts): pick a machine, check it over SSH, install, pair. The work
// runs in this Mac's daemon (`server.*`); this keeps the flow's state outside the component, so
// leaving Settings mid-install and coming back shows where it is, and the pairing still happens.
import type { Server, ServerCheck, ServerJob, ServerTargets } from '@bosun/client'
import { reactive } from 'vue'
import { app, onChanged, pairHost } from '../store'

export type Stage = 'closed' | 'pick' | 'checking' | 'checked' | 'installing' | 'done'

export const flow = reactive({
  stage: 'closed' as Stage,
  targets: null as ServerTargets | null,
  target: '',
  port: 7717,
  bindAll: false,
  check: null as ServerCheck | null,
  job: null as ServerJob | null,
  error: '',
  /** The app's key for the host once it is paired. */
  hostKey: '',
  /** Servers this Mac installed (to offer "Stop and remove from server"). */
  servers: [] as Server[],
  /** The target's host key, when this Mac does not know it yet: shown so the owner can trust it. */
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

export function openFlow(): void {
  if (flow.stage === 'installing') {
    flow.hidden = false
    return
  }
  Object.assign(flow, { stage: 'pick', check: null, job: null, error: '', hostKey: '', unknownKey: null, hidden: false })
  void local()
    ?.client.call('server.targets')
    .then((t) => (flow.targets = t))
    .catch(() => (flow.targets = { ssh_hosts: [], tailscale: [] }))
}

export function closeFlow(): void {
  if (flow.stage === 'installing' && flow.job?.state === 'running') {
    flow.hidden = true
    return
  }
  Object.assign(flow, { stage: 'closed', check: null, job: null, error: '', target: '', hostKey: '', unknownKey: null, hidden: false })
}

/** Stop the running install. What it already did there stays until installing again or removing. */
export async function cancelInstall(): Promise<void> {
  if (!flow.job) return
  await local()?.client.call('server.cancel', { id: flow.job.id }).catch(() => undefined)
}

/** The same rule the daemon applies, so a typo is caught before anything runs. */
export const validTarget = (t: string): boolean => /^[A-Za-z0-9._@:-]+$/.test(t) && !t.startsWith('-') && (t.match(/@/g)?.length ?? 0) <= 1

export async function checkTarget(target = flow.target): Promise<void> {
  const l = local()
  if (!l) return
  flow.target = target.trim()
  flow.error = ''
  if (!validTarget(flow.target)) {
    flow.error = 'Use a name from your SSH config, a host name or user@host.'
    return
  }
  flow.stage = 'checking'
  flow.unknownKey = null
  try {
    flow.check = await l.client.call('server.check', { target: flow.target, port: flow.port, bind_all: flow.bindAll })
    flow.stage = 'checked'
  } catch (e) {
    flow.error = (e as Error).message
    flow.stage = 'pick'
    // A host key this Mac does not know: show its fingerprint so the owner can trust it here.
    if (flow.error.includes('does not know')) {
      flow.unknownKey = await l.client.call('server.hostkey', { target: flow.target }).catch(() => null)
    }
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
  flow.unknownKey = null
  await checkTarget()
}

export async function install(): Promise<void> {
  const l = local()
  if (!l || !flow.check) return
  flow.error = ''
  try {
    flow.job = await l.client.call('server.install', { target: flow.target, port: flow.port, bind_all: flow.bindAll })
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
