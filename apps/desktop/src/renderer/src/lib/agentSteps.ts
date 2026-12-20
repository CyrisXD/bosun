// Getting an agent ready on a host: where it stands (installed, its version, who is signed in),
// its one next step (Install, Update or Sign in), and the sign-in that step starts, followed until
// it is done. Shared by Settings › Harnesses, the first run and the chat's "not ready" card.
import type { AgentStatus, SignIn } from '@bosun/client'
import { type Ref, ref, watch } from 'vue'
import type { HostConn } from '../store'

const PLAN: Record<string, string> = { max: 'Max', pro: 'Pro', plus: 'Plus', team: 'Team', enterprise: 'Enterprise', free: 'Free' }
export const planLabel = (plan: string): string => PLAN[plan] ?? plan.charAt(0).toUpperCase() + plan.slice(1)

/** One line on where the agent stands. */
export function stateLine(a: AgentStatus): string {
  if (a.state === 'missing') return 'Not installed'
  const version = a.version ? `Installed ${a.version}` : 'Installed'
  if (a.state === 'old') return `${version} · needs ${a.min_version} or newer`
  const parts = [version]
  if (a.update && a.latest) parts.push(`update to ${a.latest}`)
  const used = a.signins.find((s) => s.in_use)
  if (a.state === 'signin') parts.push(a.can_sign_in ? 'not signed in' : 'nothing to run yet')
  else if (used?.email) parts.push(`signed in as ${used.email}${used.plan ? ` · ${planLabel(used.plan)}` : ''}`)
  return parts.join(' · ')
}

export interface NextStep {
  label: 'Install' | 'Update' | 'Sign in'
  run: () => void
  primary: boolean
}

export function useAgentSteps(host: Ref<HostConn | null | undefined>) {
  const error = ref('')
  /** The agent whose install or update was just asked for. */
  const busy = ref('')
  const signin = ref<SignIn | null>(null)
  const copied = ref(false)

  async function job(a: AgentStatus, action: 'install' | 'update'): Promise<void> {
    const h = host.value
    if (!h) return
    error.value = ''
    busy.value = a.harness
    try {
      await h.client.call(action === 'install' ? 'agent.install' : 'agent.update', { harness: a.harness })
    } catch (e) {
      error.value = (e as Error).message
    }
    busy.value = ''
  }

  /** Sign in: `id` is the sign-in to do again (`''`: the system's own), `null` adds another. */
  async function signIn(harness: string, id: string | null): Promise<void> {
    const h = host.value
    if (!h) return
    error.value = ''
    copied.value = false
    try {
      signin.value = id === null ? await h.client.call('agent.signin.add', { harness }) : await h.client.call('agent.signin.again', { harness, id })
    } catch (e) {
      error.value = (e as Error).message
    }
  }
  // The daemon says `accounts` changed whenever a sign-in moves on.
  watch(
    () => host.value?.accounts,
    async () => {
      const s = signin.value
      if (!s || s.state !== 'waiting' || !host.value) return
      signin.value = await host.value.client.call('account.signin.get', { id: s.id }).catch(() => s)
    },
  )
  async function cancelSignin(): Promise<void> {
    const s = signin.value
    if (!s || !host.value) return
    if (s.state !== 'waiting') {
      signin.value = null
      return
    }
    signin.value = await host.value.client.call('account.signin.cancel', { id: s.id }).catch(() => null)
  }
  async function copyLink(): Promise<void> {
    if (!signin.value?.url) return
    await navigator.clipboard.writeText(signin.value.url).catch(() => undefined)
    copied.value = true
  }
  const openLink = (): void => void (signin.value?.url && window.bosunShell.openExternal(signin.value.url))

  /** The one next step, if there is one. */
  function next(a: AgentStatus): NextStep | null {
    if (a.job?.state === 'running') return null
    if (a.state === 'missing' && a.can_install) return { label: 'Install', run: () => void job(a, 'install'), primary: true }
    if (a.state === 'old' && a.can_install) return { label: 'Update', run: () => void job(a, 'update'), primary: true }
    if (a.state === 'signin' && a.can_sign_in) return { label: 'Sign in', run: () => void signIn(a.harness, a.signins.find((s) => s.in_use)?.id ?? ''), primary: true }
    if (a.state === 'ready' && a.update && a.can_install) return { label: 'Update', run: () => void job(a, 'update'), primary: false }
    return null
  }

  return { error, busy, signin, copied, job, signIn, cancelSignin, copyLink, openLink, next }
}
