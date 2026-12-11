// A project's control state for the Overview tab and the right panel: its run commands, its open
// pull requests and its latest commits. Read while the project is on screen.
import type { CommandState, GitCommit, ProjectPulls } from '@bosun/client'
import { reactive } from 'vue'
import { type HostConn, onChanged, selectedHost, selectedProject } from '../store'

export const ctl = reactive({
  /** `host:project` of what is loaded. */
  key: '',
  commands: [] as CommandState[],
  pulls: null as ProjectPulls | null,
  pullsLoading: false,
  commits: [] as GitCommit[],
  error: '',
})

function ctx(): { host: HostConn; id: string; key: string } | null {
  const host = selectedHost.value
  const project = selectedProject.value
  return host && project ? { host, id: project.id, key: `${host.key}:${project.id}` } : null
}

/** Point the state at the project on screen. A different project starts empty. */
function enter(): ReturnType<typeof ctx> {
  const c = ctx()
  if (c && c.key !== ctl.key) Object.assign(ctl, { key: c.key, commands: [], pulls: null, pullsLoading: false, commits: [], error: '' })
  return c
}

export async function loadCommands(): Promise<void> {
  const c = enter()
  if (!c) return
  const list = await c.host.client.call('command.list', { project_id: c.id }).catch(() => null)
  if (list && ctl.key === c.key) ctl.commands = list
}

export async function loadPulls(refresh = false): Promise<void> {
  const c = enter()
  if (!c || ctl.pullsLoading) return
  ctl.pullsLoading = true
  const pulls = await c.host.client.call('project.pulls', { id: c.id, refresh }).catch(() => null)
  if (ctl.key === c.key) {
    if (pulls) ctl.pulls = pulls
    ctl.pullsLoading = false
  }
}

export async function loadCommits(): Promise<void> {
  const c = enter()
  if (!c) return
  const log = await c.host.client.call('git.log', { project_id: c.id, limit: 12 }).catch(() => null)
  if (log && ctl.key === c.key) ctl.commits = log.commits
}

async function run(method: 'command.start' | 'command.stop', name: string): Promise<void> {
  const c = enter()
  if (!c) return
  ctl.error = ''
  try {
    const state = await c.host.client.call(method, { project_id: c.id, name })
    const i = ctl.commands.findIndex((x) => x.name === name)
    if (i >= 0 && ctl.key === c.key) ctl.commands[i] = state
  } catch (e) {
    ctl.error = e instanceof Error ? e.message : String(e)
  }
}
export const startCommand = (name: string): Promise<void> => run('command.start', name)
export const stopCommand = (name: string): Promise<void> => run('command.stop', name)

export async function commandLog(name: string): Promise<string> {
  const c = ctx()
  return c ? await c.host.client.call('command.log', { project_id: c.id, name, lines: 300 }).catch(() => '') : ''
}

onChanged((hostKey, topic) => {
  if (topic.startsWith('commands:') && ctl.key === `${hostKey}:${topic.slice(9)}`) void loadCommands()
  if (topic.startsWith('git:') && ctl.key === `${hostKey}:${topic.slice(4)}`) void loadCommits()
})
