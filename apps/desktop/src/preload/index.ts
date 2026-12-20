import { contextBridge, ipcRenderer, webUtils } from 'electron'
import type { ReportDraft } from '../main/report'
import type { UpdateState } from '../main/updates'
import type { UsageState } from '../main/usage'

const shell = {
  platform: process.platform,
  /** Address and token of the local daemon (started if needed). */
  local: (mode: 'own' | 'demo' | 'trial' = 'own', agent = '') =>
    ipcRenderer.invoke('bosun:local', mode, agent) as Promise<{ url: string; token: string; stale?: { daemon: string; app: string } } | { error: string }>,
  /** Stop the trial daemon (the trial was left, or should start over). */
  stopTrial: () => ipcRenderer.invoke('bosun:stop-trial') as Promise<void>,
  /** `pnpm dev:fresh`: the app was started to try the first run, with Claude Code's stand-in in this state. */
  fresh: process.env.BOSUN_FRESH ?? '',
  /** Tests that are not about the first run start past it (`BOSUN_FIRST_RUN=off`). */
  noFirstRun: process.env.BOSUN_FIRST_RUN === 'off',
  /** Stop the demo daemon (demo mode was switched off, or its data should start over). */
  stopDemo: () => ipcRenderer.invoke('bosun:stop-demo') as Promise<void>,
  /** Stop this computer's daemon and start everything again. `quiet`: the window only reloads. */
  restartAll: (quiet = false) => ipcRenderer.invoke('bosun:restart-all', quiet) as Promise<void>,
  /** This app's version. */
  version: __APP_VERSION__,
  /** What is known about a newer version. */
  update: () => ipcRenderer.invoke('bosun:update-state') as Promise<UpdateState>,
  checkUpdate: () => ipcRenderer.invoke('bosun:update-check') as Promise<UpdateState>,
  /** Quit, install the downloaded version and start again. False when there is nothing to install. */
  installUpdate: () => ipcRenderer.invoke('bosun:update-install') as Promise<boolean>,
  /** Hear every change of the update's state. Returns a function that stops listening. */
  onUpdate: (run: (s: UpdateState) => void) => {
    const heard = (_e: unknown, s: UpdateState) => run(s)
    ipcRenderer.on('bosun:update', heard)
    return () => void ipcRenderer.off('bosun:update', heard)
  },
  /** The count of installs in use: the owner's switch and exactly what is sent. */
  usage: () => ipcRenderer.invoke('bosun:usage') as Promise<UsageState>,
  setUsage: (on: boolean) => ipcRenderer.invoke('bosun:set-usage', on) as Promise<UsageState>,
  /** What the window's last crash was ('' for none). Told once. */
  crashed: () => ipcRenderer.invoke('bosun:crashed') as Promise<string>,
  /** A problem report to read and edit: version, system, what happened, the end of the daemon log (secrets taken out). */
  reportDraft: (what: string, daemon?: string) => ipcRenderer.invoke('bosun:report-draft', what, daemon) as Promise<ReportDraft>,
  /** Open the report as a new GitHub issue in the browser. */
  reportOpen: (title: string, body: string) => ipcRenderer.invoke('bosun:report-open', title, body) as Promise<void>,
  /** Remote hosts the owner added earlier. */
  hosts: () => ipcRenderer.invoke('bosun:hosts') as Promise<{ key: string; url: string; token: string }[]>,
  saveHosts: (list: { key: string; url: string; token: string }[]) => ipcRenderer.invoke('bosun:save-hosts', list) as Promise<void>,
  /** When the main process started, in ms since the epoch. For start-up timing. */
  started: () => ipcRenderer.invoke('bosun:started') as Promise<number>,
  pickFolder: () => ipcRenderer.invoke('bosun:pick-folder') as Promise<string | null>,
  /** Where a dropped or pasted file is on disk, or '' for one that is only in memory (a pasted picture). */
  pathOf: (file: File): string => {
    try {
      return webUtils.getPathForFile(file)
    } catch {
      return ''
    }
  },
  pickFiles: () => ipcRenderer.invoke('bosun:pick-files') as Promise<{ name: string; path: string }[]>,
  /** Save text as a file. Returns where it went, or null if the owner cancelled. */
  /** A picture into Downloads under a name of its own (no dialog). Returns the path. */
  saveImage: (name: string, bytes: ArrayBuffer) => ipcRenderer.invoke('bosun:save-image', name, bytes) as Promise<string | null>,
  /** A picture opened in the system's own viewer, from a copy in the temp folder. */
  openImage: (name: string, bytes: ArrayBuffer) => ipcRenderer.invoke('bosun:open-image', name, bytes) as Promise<void>,
  saveText: (name: string, text: string) => ipcRenderer.invoke('bosun:save-text', name, text) as Promise<string | null>,
  /** The pairing link on the clipboard, or null when the clipboard holds anything else. */
  copiedPairLink: () => ipcRenderer.invoke('bosun:copied-pair-link') as Promise<string | null>,
  openExternal: (url: string) => ipcRenderer.invoke('bosun:open-external', url) as Promise<void>,
  /** A picture of a browser pane's page (base64 PNG), by its web contents id. */
  paneShot: (id: number) => ipcRenderer.invoke('bosun:pane-shot', id) as Promise<string | null>,
  /** The text of the frames inside a browser pane's page, by its web contents id. */
  paneFrames: (id: number) => ipcRenderer.invoke('bosun:pane-frames', id) as Promise<{ url: string; text: string }[]>,
  /** A pane of a walled agent: its own pages (served from `own`, '' for this computer) reach only themselves. `null`: not walled. */
  paneWall: (id: number, own: string | null) => ipcRenderer.invoke('bosun:pane-wall', id, own) as Promise<void>,
  /** Forget the browser pane's cookies, storage and cache. */
  paneClear: () => ipcRenderer.invoke('bosun:pane-clear') as Promise<void>,
  /** The number on the Dock icon: chats that need the owner or have replies not yet read. 0 clears it. */
  setBadge: (n: number) => ipcRenderer.invoke('bosun:set-badge', n) as Promise<void>,
  /** The app menu's Terminal › New Shell (⌘`) was chosen. Returns a function that stops listening. */
  onOpenShell: (run: () => void) => {
    const heard = () => run()
    ipcRenderer.on('bosun:open-shell', heard)
    return () => void ipcRenderer.off('bosun:open-shell', heard)
  },
  /** Under the desktop tests the window is never focused; the page counts as looked at. */
  e2e: Boolean(process.env.BOSUN_E2E),
  installService: () => ipcRenderer.invoke('bosun:install-service') as Promise<{ path: string } | { error: string }>,
}

export type { ReportDraft, UpdateState, UsageState }
export type BosunShell = typeof shell
contextBridge.exposeInMainWorld('bosunShell', shell)
