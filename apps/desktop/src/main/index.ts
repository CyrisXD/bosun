import { app, BrowserWindow, clipboard, dialog, ipcMain, type IpcMainInvokeEvent, Menu, MenuItem, type MenuItemConstructorOptions, nativeTheme, session, shell, webContents } from 'electron'
import { existsSync, mkdirSync, readdirSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import icon from '../../resources/icon.png?asset'
import { bosunHome, daemonBinary, ensureLocalDaemon, stopDemoDaemon, stopTrialDaemon, trialAgent, demoWasUsed, stopLocalDaemon, stopOwnDaemon } from './daemon'
import { loadHosts, saveHosts } from './hosts'
import { buildReport, issueUrl } from './report'
import { installService } from './service'
import { checkForUpdates, installUpdate, updateState, watchUpdates } from './updates'
import { loadUsage, setUsage, type UsageState, usageSends, watchUsage } from './usage'
import { APP_VERSION } from './version'

// The main process stays thin: window, deep links, daemon launch. Everything else is in the daemon.
const started = Date.now()

// Before the first release the app's own data folder (saved hosts, window state) was named after
// this workspace, "desktop". It is "Bosun" now: a folder from then is taken along, once.
function adoptOldData(): void {
  if (process.argv.some((a) => a.startsWith('--user-data-dir'))) return
  const now = app.getPath('userData')
  const old = join(dirname(now), 'desktop')
  if (now === old || existsSync(join(now, 'Local Storage')) || !existsSync(join(old, 'Local Storage'))) return
  try {
    // The new folder may be there already (the crash handler makes it before this runs): what
    // it has stays, everything else moves over.
    mkdirSync(now, { recursive: true })
    for (const name of readdirSync(old)) {
      if (!existsSync(join(now, name))) renameSync(join(old, name), join(now, name))
    }
    rmSync(old, { recursive: true, force: true })
  } catch {
    // Left where it is: the app starts with fresh window state, and no data of the daemon's is lost.
  }
}
adoptOldData()
/** The browser pane's own cookie jar and storage, apart from the app's. */
const PANE_PARTITION = 'persist:bosun-pane'
/** Under the desktop tests the app stays in the background: no Dock icon, never takes focus. */
const QUIET = Boolean(process.env.BOSUN_E2E) && !process.env.BOSUN_E2E_FOREGROUND
// Tests only: names that go to a stand-in server on this machine (Chromium's host resolver rules),
// so a test can show the pane a site that is not this machine's.
if (process.env.BOSUN_E2E && process.env.BOSUN_E2E_HOST_RULES) {
  app.commandLine.appendSwitch('host-resolver-rules', process.env.BOSUN_E2E_HOST_RULES)
}

function createWindow(): void {
  const win = new BrowserWindow({
    width: 1320,
    height: 840,
    // The rail (76), the narrowest list (220), the chat (380) and the panel (300).
    minWidth: 980,
    minHeight: 560,
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#0b0c0e' : '#ffffff',
    titleBarStyle: 'hiddenInset',
    trafficLightPosition: { x: 16, y: 16 },
    // Linux: the desktop's own title bar, and the menu bar away until Alt is pressed.
    autoHideMenuBar: true,
    icon,
    show: !QUIET,
    // `webviewTag`: the browser pane. What a pane's page may be is fixed in `will-attach-webview` below.
    webPreferences: {
      preload: join(import.meta.dirname, '../preload/index.mjs'),
      sandbox: false,
      webviewTag: true,
      // A window that is not in front still animates and runs its timers at full speed in tests.
      backgroundThrottling: !QUIET,
    },
  })
  if (QUIET) {
    // Shown, so it paints and animates as in real use, but fully see-through, click-through and
    // never focused: the owner keeps working on what is behind it. Tests drive and capture the page over CDP.
    win.setOpacity(0)
    win.setIgnoreMouseEvents(true)
    win.setFocusable(false)
    win.showInactive()
  }
  // The window only ever shows the app. A link or file dropped on it, or a page script, must not take
  // it elsewhere: the preload (and with it the daemon's token) would go along.
  win.webContents.on('will-navigate', (e, url) => {
    if (!ownPage(url)) e.preventDefault()
  })
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:/.test(url)) void shell.openExternal(url)
    return { action: 'deny' }
  })
  // Right-click in a text field, or on selected text, where the page has no menu of its own.
  win.webContents.on('context-menu', (_event, at) => {
    const items: MenuItemConstructorOptions[] = at.isEditable
      ? [
          { role: 'cut', enabled: at.editFlags.canCut },
          { role: 'copy', enabled: at.editFlags.canCopy },
          { role: 'paste', enabled: at.editFlags.canPaste },
          { type: 'separator' },
          { role: 'selectAll', enabled: at.editFlags.canSelectAll },
        ]
      : at.selectionText.trim()
        ? [{ role: 'copy' }]
        : []
    if (items.length) Menu.buildFromTemplate(items).popup({ window: win })
  })
  if (process.env.ELECTRON_RENDERER_URL) void win.loadURL(process.env.ELECTRON_RENDERER_URL)
  else void win.loadFile(join(import.meta.dirname, '../renderer/index.html'))
}

/** The app's own page: the dev server, or the built index.html. */
function ownPage(url: string | undefined): boolean {
  if (!url) return false
  const dev = process.env.ELECTRON_RENDERER_URL
  if (dev) return url.startsWith(new URL(dev).origin + '/')
  return url.split(/[?#]/)[0] === pathToFileURL(join(import.meta.dirname, '../renderer/index.html')).href
}

/** `ipcMain.handle` that answers only the app's own page, never a frame or page it was taken to. */
function handle(channel: string, fn: (e: IpcMainInvokeEvent, ...args: any[]) => unknown): void {
  ipcMain.handle(channel, (e, ...args) => {
    if (!ownPage(e.senderFrame?.url)) throw new Error('not the app')
    return fn(e, ...args)
  })
}

handle('bosun:local', async (_e, mode: unknown, agent: unknown) => {
  try {
    return await ensureLocalDaemon(app.getAppPath(), process.resourcesPath, mode === 'demo' || mode === 'trial' ? mode : 'own', trialAgent(agent))
  } catch (e) {
    return { error: (e as Error).message }
  }
})
handle('bosun:set-badge', (_e, n: unknown) => {
  const count = typeof n === 'number' && Number.isFinite(n) ? Math.max(0, Math.floor(n)) : 0
  app.setBadgeCount(count)
})
handle('bosun:stop-demo', () => stopDemoDaemon())
handle('bosun:stop-trial', () => stopTrialDaemon())
// Restart everything: this computer's daemon (and the demo one) stops, then the app starts again and
// starts a fresh daemon. In development the app reloads instead (electron-vite ends with it).
// `quiet`: only the daemon starts again and the window reloads (after an update, when no agent is working).
handle('bosun:restart-all', async (_e, quiet: unknown) => {
  await Promise.all([stopLocalDaemon(), stopDemoDaemon(), stopTrialDaemon()])
  if (quiet === true || process.env.ELECTRON_RENDERER_URL || process.env.BOSUN_E2E) {
    for (const w of BrowserWindow.getAllWindows()) w.webContents.reloadIgnoringCache()
    return
  }
  demoStopped = true
  app.relaunch()
  app.exit(0)
})
handle('bosun:started', () => started)
handle('bosun:update-state', () => updateState())
handle('bosun:update-check', () => checkForUpdates())
handle('bosun:update-install', () => installUpdate())
handle('bosun:hosts', () => loadHosts(app.getPath('userData')))
handle('bosun:save-hosts', (_e, list: unknown) => saveHosts(app.getPath('userData'), list))
handle('bosun:pick-folder', async () => {
  const r = await dialog.showOpenDialog({ properties: ['openDirectory'] })
  return r.canceled ? null : (r.filePaths[0] ?? null)
})
handle('bosun:pick-files', async () => {
  const r = await dialog.showOpenDialog({ properties: ['openFile', 'multiSelections'] })
  return r.canceled ? [] : r.filePaths.map((path) => ({ name: basename(path), path }))
})
// Save text the app made (an export) where the owner chooses. Tests name a folder instead.
/** The file type of picture bytes, from their first bytes (the viewer's pictures are PNG, JPEG, GIF or WebP). */
function pictureExt(b: Buffer): string {
  if (b[0] === 0xff && b[1] === 0xd8) return 'jpg'
  if (b.subarray(0, 4).toString('latin1') === 'GIF8') return 'gif'
  if (b.subarray(8, 12).toString('latin1') === 'WEBP') return 'webp'
  return 'png'
}
/** A file name from a picture's description: short, safe, and not taken in `dir`. */
function pictureName(dir: string, name: string, ext: string): string {
  const stem = basename(String(name)).replace(/\.[a-z0-9]{2,4}$/i, '').replace(/[^A-Za-z0-9_ -]+/g, '').trim().slice(0, 60) || 'picture'
  for (let i = 1; ; i++) {
    const file = join(dir, i === 1 ? `${stem}.${ext}` : `${stem} ${i}.${ext}`)
    if (!existsSync(file)) return file
  }
}
handle('bosun:save-image', (_e, name: string, bytes: ArrayBuffer) => {
  const b = Buffer.from(bytes)
  if (b.length > 50 * 1024 * 1024) return null
  const dir = process.env.BOSUN_SAVE_DIR || app.getPath('downloads')
  mkdirSync(dir, { recursive: true })
  const path = pictureName(dir, name, pictureExt(b))
  writeFileSync(path, b)
  return path
})
handle('bosun:open-image', async (_e, name: string, bytes: ArrayBuffer) => {
  const b = Buffer.from(bytes)
  if (b.length > 50 * 1024 * 1024) return
  const dir = join(tmpdir(), 'bosun-pictures')
  mkdirSync(dir, { recursive: true })
  const path = pictureName(dir, name, pictureExt(b))
  writeFileSync(path, b)
  if (process.env.BOSUN_E2E) {
    ;((globalThis as { bosunOpened?: string[] }).bosunOpened ??= []).push(path)
    return
  }
  await shell.openPath(path)
})
handle('bosun:save-text', async (_e, name: string, text: string) => {
  const safe = basename(String(name)).replace(/[^A-Za-z0-9_.-]+/g, '-') || 'export.txt'
  let path: string | undefined
  if (process.env.BOSUN_SAVE_DIR) {
    mkdirSync(process.env.BOSUN_SAVE_DIR, { recursive: true })
    path = join(process.env.BOSUN_SAVE_DIR, safe)
  } else {
    const r = await dialog.showSaveDialog({ defaultPath: join(app.getPath('downloads'), safe) })
    if (!r.canceled) path = r.filePath
  }
  if (!path) return null
  writeFileSync(path, String(text))
  return path
})
// Only a pairing link leaves the clipboard: the rest of it stays out of the page.
handle('bosun:copied-pair-link', async () => {
  const text = (await clipboard.readText()).trim()
  return /^bosun:\/\/pair\/\S+$/.test(text) ? text : null
})
function openInBrowser(url: string): void {
  if (!/^https?:/.test(url)) return
  // Tests never open the owner's browser: they read what would have opened.
  if (process.env.BOSUN_E2E) {
    const g = globalThis as { bosunOpened?: string[] }
    ;(g.bosunOpened ??= []).push(url)
    return
  }
  void shell.openExternal(url)
}
handle('bosun:open-external', (_e, url: string) => openInBrowser(url))

// The count of installs in use (see usage.ts). A development build and the tests count nothing,
// unless a test names a stand-in site of its own.
const USAGE_URL = process.env.BOSUN_USAGE_URL ?? 'https://bosun.sudolabs.nz/api/count'
const USAGE_ACTIVE = Boolean(process.env.BOSUN_USAGE_URL) || (app.isPackaged && !process.env.BOSUN_E2E)
function usageState(): UsageState {
  const dir = app.getPath('userData')
  return { on: loadUsage(dir).on, active: USAGE_ACTIVE, sends: usageSends(dir, APP_VERSION) }
}
handle('bosun:usage', () => usageState())
handle('bosun:set-usage', (_e, on: unknown) => {
  setUsage(app.getPath('userData'), on === true)
  return usageState()
})

// A problem report (see report.ts): drafted here, read and edited by the owner, then opened as a
// new GitHub issue in their browser. Nothing is sent by the app itself.
let crashed = ''
let reloadedAt = 0
app.on('render-process-gone', (_e, wc, details) => {
  if (wc.getType() !== 'window' || details.reason === 'clean-exit') return
  crashed = `Bosun's window stopped by itself (${details.reason}, exit code ${details.exitCode}).`
  // Bring the window back, but not in a loop.
  if (Date.now() - reloadedAt < 30_000) return
  reloadedAt = Date.now()
  wc.reload()
})
/** What the last crash of the window was, told once. */
handle('bosun:crashed', () => {
  const was = crashed
  crashed = ''
  return was
})
handle('bosun:report-draft', (_e, what: unknown, daemon: unknown) =>
  buildReport({
    what: typeof what === 'string' ? what.slice(0, 2000) : '',
    version: APP_VERSION,
    daemon: typeof daemon === 'string' ? daemon.slice(0, 40) : undefined,
    os: `${process.platform} ${process.getSystemVersion()}`,
    arch: process.arch,
    bosunHome: bosunHome(),
    userHome: homedir(),
    dumps: app.getPath('crashDumps'),
  }),
)
handle('bosun:report-open', (_e, title: unknown, body: unknown) => openInBrowser(issueUrl(String(title ?? '').slice(0, 200), String(body ?? '').slice(0, 20_000))))
handle('bosun:install-service', async () => {
  const bin = daemonBinary(app.getAppPath(), process.resourcesPath)
  if (!bin) return { error: 'Could not find the bosund binary.' }
  try {
    return { path: await installService(bin, bosunHome()) }
  } catch (e) {
    return { error: (e as Error).message }
  }
})

// The browser pane shows pages from anywhere, so each one is a guest with nothing of the app's:
// no preload, no Node, its own sandboxed process, the pane's own session, and http(s) only.
app.on('web-contents-created', (_e, contents) => {
  contents.on('will-attach-webview', (event, prefs, params) => {
    delete prefs.preload
    prefs.nodeIntegration = false
    prefs.nodeIntegrationInSubFrames = false
    prefs.contextIsolation = true
    prefs.sandbox = true
    prefs.webSecurity = true
    prefs.allowRunningInsecureContent = false
    // This computer's own host has the pane's first session; each other host one of its own
    // (`persist:bosun-pane-<id>`), so its agents never ride sign-ins made for another's.
    const ok = params.partition === PANE_PARTITION || /^persist:bosun-pane-[a-z0-9]{1,40}$/.test(params.partition ?? '')
    if (!ok || !/^https?:\/\//.test(params.src ?? '')) {
      event.preventDefault()
      return
    }
    paneSession(params.partition)
  })
  if (contents.getType() !== 'webview') return
  // A link that asks for a new window opens in the pane itself.
  contents.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//.test(url) && !leavesWall(contents.id, contents.getURL(), url)) void contents.loadURL(url).catch(() => {})
    return { action: 'deny' }
  })
  const httpOnly = (event: Electron.Event, url: string): void => {
    if (!/^https?:\/\//.test(url)) event.preventDefault()
  }
  contents.on('will-navigate', (event, url) => {
    httpOnly(event, url)
    // A page a walled agent wrote does not send the pane elsewhere by itself.
    if (leavesWall(contents.id, contents.getURL(), url)) event.preventDefault()
  })
  contents.on('will-redirect', httpOnly)
  // `loadURL` asks nobody above: a page that is not a web page is stopped as it starts.
  contents.on('did-start-navigation', (_event, url, _inPlace, isMainFrame) => {
    // Not in this same step: stopping a load from inside its own start takes the app down.
    if (isMainFrame && !/^https?:\/\//.test(url) && url !== 'about:blank') setImmediate(() => !contents.isDestroyed() && contents.stop())
  })
  contents.once('destroyed', () => walledPanes.delete(contents.id))
})

/** Panes of walled agents, by guest id: the machine their own pages come from ('' is this computer). */
const walledPanes = new Map<number, string>()
/** A name for this computer, in any spelling. */
const loopName = (n: string): boolean => {
  n = n.toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '')
  return n === 'localhost' || n.endsWith('.localhost') || n === '::1' || n === '::' || n === '0.0.0.0' || /^127(\.\d+){3}$/.test(n) || /^::ffff:(127\.|7f)/.test(n)
}
/** Is `url` a page the walled agent can write itself (on its host's machine)? */
function agentPage(own: string, url: string): boolean {
  try {
    const name = new URL(url).hostname
    return own ? name === own : loopName(name)
  } catch {
    return false
  }
}
/** Would going from `from` to `to` take a walled agent's own page out to another machine? */
function leavesWall(guest: number | undefined, from: string, to: string): boolean {
  const own = guest === undefined ? undefined : walledPanes.get(guest)
  return own !== undefined && agentPage(own, from) && !agentPage(own, to)
}
handle('bosun:pane-wall', (e, id: unknown, own: unknown) => {
  const guest = typeof id === 'number' ? webContents.fromId(id) : undefined
  if (!guest || guest.getType() !== 'webview' || guest.hostWebContents !== e.sender) return
  if (typeof own === 'string' && own.length < 256) walledPanes.set(guest.id, own.toLowerCase())
  else walledPanes.delete(guest.id)
})

// A picture of a pane's page, as base64 PNG. Only for a pane of the window that asks.
handle('bosun:pane-shot', async (e, id: unknown) => {
  const guest = typeof id === 'number' ? webContents.fromId(id) : undefined
  if (!guest || guest.getType() !== 'webview' || guest.hostWebContents !== e.sender) return null
  // A pane that is not on screen is not painted, and asking for its picture this way may never
  // answer: it gets a moment, then the page draws itself for a picture instead.
  const late = new Promise<null>((done) => setTimeout(() => done(null), 1200))
  const image = await Promise.race([guest.capturePage().catch(() => null), late])
  if (image && !image.isEmpty()) return image.toPNG().toString('base64')
  try {
    guest.debugger.attach('1.3')
    const shot = (await guest.debugger.sendCommand('Page.captureScreenshot', { format: 'png' })) as { data?: string }
    return shot.data ?? null
  } catch {
    return null
  } finally {
    if (guest.debugger.isAttached()) guest.debugger.detach()
  }
})
// The text of the frames inside a pane's page (an embedded document, such as a claude.ai
// artifact, is a page of its own that the page's script cannot read). Only for a pane of the
// window that asks.
handle('bosun:pane-frames', async (e, id: unknown) => {
  const guest = typeof id === 'number' ? webContents.fromId(id) : undefined
  if (!guest || guest.getType() !== 'webview' || guest.hostWebContents !== e.sender) return []
  const late = new Promise<string>((done) => setTimeout(() => done(''), 2000))
  const frames = guest.mainFrame.framesInSubtree.filter((f) => f !== guest.mainFrame).slice(0, 20)
  const read = await Promise.all(
    frames.map(async (f) => {
      const text = await Promise.race([
        f.executeJavaScript("document.body ? document.body.innerText : ''").then(String, () => ''),
        late,
      ])
      return { url: f.url, text }
    }),
  )
  return read.filter((f) => f.text.trim())
})
handle('bosun:pane-clear', async () => {
  for (const name of paneSessions) {
    const pane = session.fromPartition(name)
    await pane.clearStorageData()
    await pane.clearCache()
  }
})

/** The pane's sessions set up so far. */
const paneSessions = new Set<string>()
// Pages in the pane get no camera, microphone, location or notifications, and save no files.
function paneSession(name: string): void {
  if (paneSessions.has(name)) return
  paneSessions.add(name)
  const pane = session.fromPartition(name)
  pane.setPermissionRequestHandler((_contents, _permission, done) => done(false))
  pane.setPermissionCheckHandler(() => false)
  pane.on('will-download', (event) => event.preventDefault())
  // Nothing in a pane reads this computer's files.
  try {
    pane.protocol.handle('file', () => new Response(null, { status: 403 }))
  } catch {
    // Already handled for this session.
  }
  // What each request started as, to tell a redirect that leaves a walled agent's own page.
  const began = new Map<number, string>()
  /** Names another machine's host was found pointing at this computer, and when. */
  const resolved = new Map<string, { at: number; here: boolean }>()
  pane.webRequest.onBeforeRequest((details, done) => {
    const { url } = details
    if (!/^(https?|wss?):/i.test(url)) return done({})
    const first = began.get(details.id) ?? url
    if (!began.has(details.id)) {
      if (began.size > 2000) began.clear()
      began.set(details.id, url)
    }
    // A walled agent's own pages load, frame, fetch and redirect to nothing but themselves.
    const guest = details.webContentsId
    const from = details.resourceType === 'mainFrame' ? first : (details.frame?.top?.url ?? (guest === undefined ? '' : (webContents.fromId(guest)?.getURL() ?? '')))
    if (leavesWall(guest, from, url)) return done({ cancel: true })
    // Another machine's host never reaches this computer's own servers under another name (a
    // public name that resolves here): only by `localhost`, which the app keeps from it.
    if (name === PANE_PARTITION) return done({})
    let host = ''
    try {
      host = new URL(url).hostname
    } catch {
      return done({})
    }
    if (loopName(host) || /^[\d.]+$|:/.test(host)) return done({})
    const known = resolved.get(host)
    if (known && Date.now() - known.at < 30_000) return done(known.here ? { cancel: true } : {})
    void pane
      .resolveHost(host)
      .then((r) => r.endpoints.some((p) => loopName(p.address)), () => false)
      .then((here) => {
        if (resolved.size > 500) resolved.clear()
        resolved.set(host, { at: Date.now(), here })
        done(here ? { cancel: true } : {})
      })
  })
  // A pane that is a phone (narrow; see the renderer's paneDevice) says so in the client hints
  // too, as Chrome on Android does: sites that ask them, not the user agent, then agree.
  pane.webRequest.onBeforeSendHeaders((details, done) => {
    const headers = details.requestHeaders
    const agent = headers['User-Agent'] ?? ''
    if (/ Mobile Safari\//.test(agent) && /Android/.test(agent)) {
      for (const k of Object.keys(headers)) {
        if (/^sec-ch-ua-(mobile|platform)$/i.test(k)) delete headers[k]
      }
      headers['Sec-CH-UA-Mobile'] = '?1'
      headers['Sec-CH-UA-Platform'] = '"Android"'
    }
    done({ requestHeaders: headers })
  })
}

void app.whenReady().then(() => {
  paneSession(PANE_PARTITION)
  app.setAboutPanelOptions({
    applicationName: 'Bosun',
    applicationVersion: `${APP_VERSION} (beta)`,
    version: '',
    copyright: 'Free software under the AGPL-3.0.\nhttps://github.com/CyrisXD/bosun',
    website: 'https://bosun.sudolabs.nz',
    iconPath: icon,
  })
  // In development the app is not packaged, so the Dock would show Electron's own icon.
  if (process.platform === 'darwin' && !app.isPackaged) app.dock?.setIcon(icon)
  // An accessory app has no Dock icon and is not made active when its window opens.
  if (QUIET && process.platform === 'darwin') app.setActivationPolicy('accessory')
  // ⌘` as a menu accelerator: macOS takes the key for "cycle windows" before a page sees it, but
  // not from the app's own menu. The renderer also listens for it, as a fallback.
  const menu = Menu.getApplicationMenu()
  if (menu) {
    // Before Window and Help, where a Mac app's own menus go.
    const at = menu.items.findIndex((i) => ['windowmenu', 'help'].includes(String(i.role).toLowerCase()) || ['Window', 'Help'].includes(i.label))
    menu.insert(
      at < 0 ? menu.items.length : at,
      new MenuItem({
        label: 'Terminal',
        submenu: [{ id: 'new-shell', label: 'New Shell', accelerator: 'CmdOrCtrl+`', click: (_item, win) => (win as BrowserWindow | undefined)?.webContents.send('bosun:open-shell') }],
      }),
    )
    Menu.setApplicationMenu(menu)
  }
  createWindow()
  watchUpdates()
  // Ten minutes in: a person on their first run has had the time to find the switch.
  if (USAGE_ACTIVE) watchUsage(app.getPath('userData'), USAGE_URL, APP_VERSION, process.env.BOSUN_USAGE_URL ? 500 : 10 * 60_000)
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow()
  })
})

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin' || process.env.BOSUN_E2E) app.quit()
})
let demoStopped = false
app.on('will-quit', (e) => {
  if (process.env.BOSUN_E2E) stopOwnDaemon()
  // The demo does not outlive the app: the next demo starts with fresh data and times.
  if (demoStopped || !(process.env.BOSUN_E2E || demoWasUsed())) return
  e.preventDefault()
  demoStopped = true
  // exit, not quit: a second quit from inside will-quit is ignored and the app never ends.
  void Promise.all([stopDemoDaemon(), stopTrialDaemon()]).finally(() => app.exit(0))
})
