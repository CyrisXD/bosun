// Updates from GitHub Releases, through electron-updater.
// An AppImage and a macOS build signed with a Developer ID update themselves. Any other build
// (the ad-hoc signed macOS one, a .deb) only learns that a version is out and where to get it.
// The code is the same for both: `self` decides whether the file is fetched.
import { app, BrowserWindow } from 'electron'
import electronUpdater, { type UpdateInfo } from 'electron-updater'
import { execFile } from 'node:child_process'
import { APP_VERSION } from './version'

export interface UpdateState {
  /** This app's version. */
  current: string
  /** `off`: this build never checks (development). */
  status: 'off' | 'idle' | 'checking' | 'none' | 'available' | 'downloading' | 'ready' | 'error'
  /** The version that is out. */
  version?: string
  /** Download progress, 0 to 100. */
  percent?: number
  /** The app installs it by itself; otherwise the owner downloads it from `url`. */
  self: boolean
  /** The release's page. */
  url?: string
  error?: string
  /** When the last check ended, in ms since the epoch. */
  checkedAt?: number
}

const RELEASES = 'https://github.com/CyrisXD/bosun/releases'
/** A stand-in update server (a folder with latest*.yml and the files), for tests and trials. */
const FEED = process.env.BOSUN_UPDATE_URL
const state: UpdateState = { current: APP_VERSION, status: 'off', self: false }
let ready: Promise<boolean> | null = null

export function updateState(): UpdateState {
  return { ...state }
}

function set(next: Partial<UpdateState>): void {
  Object.assign(state, next)
  for (const w of BrowserWindow.getAllWindows()) w.webContents.send('bosun:update', updateState())
}

/** Is this macOS app signed with a Developer ID? Squirrel refuses to swap in anything else. */
function developerId(): Promise<boolean> {
  if (process.env.BOSUN_UPDATE_SELF) return Promise.resolve(process.env.BOSUN_UPDATE_SELF === '1')
  const bundle = app.getPath('exe').replace(/\/Contents\/MacOS\/[^/]+$/, '')
  return new Promise((done) => {
    execFile('/usr/bin/codesign', ['-dv', '--verbose=2', bundle], { timeout: 5000 }, (_err, _out, stderr) => {
      done(/^Authority=Developer ID Application:/m.test(String(stderr)))
    })
  })
}

async function canSelfUpdate(): Promise<boolean> {
  if (process.env.BOSUN_UPDATE_SELF) return process.env.BOSUN_UPDATE_SELF === '1'
  if (process.platform === 'linux') return Boolean(process.env.APPIMAGE)
  if (process.platform === 'darwin') return developerId()
  return false
}

/** Set the updater up once. False when this build never checks. */
function setup(): Promise<boolean> {
  ready ??= (async () => {
    if (!app.isPackaged && !FEED) return false
    const updater = electronUpdater.autoUpdater
    const self = await canSelfUpdate()
    if (FEED) {
      updater.forceDevUpdateConfig = true
      updater.setFeedURL({ provider: 'generic', url: FEED })
    }
    updater.autoDownload = self
    updater.autoInstallOnAppQuit = self
    updater.allowDowngrade = false
    updater.logger = null
    const page = (v: string): string => `${RELEASES}/tag/v${v}`
    updater.on('checking-for-update', () => set({ status: 'checking', error: undefined }))
    updater.on('update-not-available', () => set({ status: 'none', version: undefined, checkedAt: Date.now() }))
    updater.on('update-available', (info: UpdateInfo) =>
      set({ status: self ? 'downloading' : 'available', version: info.version, url: page(info.version), percent: 0, checkedAt: Date.now() }),
    )
    updater.on('download-progress', (p) => set({ status: 'downloading', percent: Math.round(p.percent) }))
    updater.on('update-downloaded', (info: UpdateInfo) => set({ status: 'ready', version: info.version, url: page(info.version), percent: 100 }))
    // A failed check is not news (offline, or the repository is not public yet): it shows only
    // in Settings, after the owner asked. A failed download falls back to the Download button.
    updater.on('error', (e) =>
      set(state.version ? { status: 'available', error: e.message } : { status: 'error', error: e.message, checkedAt: Date.now() }),
    )
    set({ status: 'idle', self })
    return true
  })()
  return ready
}

export async function checkForUpdates(): Promise<UpdateState> {
  if (!(await setup())) return updateState()
  if (state.status === 'checking' || state.status === 'downloading' || state.status === 'ready') return updateState()
  try {
    await electronUpdater.autoUpdater.checkForUpdates()
  } catch {
    // Told through the `error` event already.
  }
  return updateState()
}

/** Quit, install what was downloaded, and start again. */
export function installUpdate(): boolean {
  if (state.status !== 'ready' || !state.self) return false
  electronUpdater.autoUpdater.quitAndInstall(false, true)
  return true
}

/** Check a little after start-up, then four times a day. */
export function watchUpdates(): void {
  void setup().then((on) => {
    if (!on) return
    setTimeout(() => void checkForUpdates(), FEED ? 500 : 15_000)
    setInterval(() => void checkForUpdates(), 6 * 3600 * 1000).unref()
  })
}
