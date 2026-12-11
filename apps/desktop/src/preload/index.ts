import { contextBridge, ipcRenderer } from 'electron'

const shell = {
  platform: process.platform,
  /** Address and token of the local daemon (started if needed). */
  local: () => ipcRenderer.invoke('bosun:local') as Promise<{ url: string; token: string } | { error: string }>,
  /** When the main process started, in ms since the epoch. For start-up timing. */
  started: () => ipcRenderer.invoke('bosun:started') as Promise<number>,
  pickFolder: () => ipcRenderer.invoke('bosun:pick-folder') as Promise<string | null>,
  pickFiles: () => ipcRenderer.invoke('bosun:pick-files') as Promise<{ name: string; path: string }[]>,
  openExternal: (url: string) => ipcRenderer.invoke('bosun:open-external', url) as Promise<void>,
  installService: () => ipcRenderer.invoke('bosun:install-service') as Promise<{ path: string } | { error: string }>,
}

export type BosunShell = typeof shell
contextBridge.exposeInMainWorld('bosunShell', shell)
