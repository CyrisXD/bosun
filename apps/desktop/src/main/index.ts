import { app, BrowserWindow, dialog, ipcMain, Menu, type MenuItemConstructorOptions, nativeTheme, shell } from 'electron'
import { mkdirSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import icon from '../../resources/icon.png?asset'
import { bosunHome, daemonBinary, ensureLocalDaemon, stopOwnDaemon } from './daemon'
import { loadHosts, saveHosts } from './hosts'
import { installService } from './service'

// The main process stays thin: window, deep links, daemon launch. Everything else is in the daemon.
const started = Date.now()

function createWindow(): void {
  const win = new BrowserWindow({
    width: 1320,
    height: 840,
    minWidth: 920,
    minHeight: 560,
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#0b0c0e' : '#ffffff',
    titleBarStyle: 'hiddenInset',
    trafficLightPosition: { x: 16, y: 16 },
    icon,
    webPreferences: { preload: join(import.meta.dirname, '../preload/index.mjs'), sandbox: false },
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

ipcMain.handle('bosun:local', async () => {
  try {
    return await ensureLocalDaemon(app.getAppPath(), process.resourcesPath)
  } catch (e) {
    return { error: (e as Error).message }
  }
})
ipcMain.handle('bosun:started', () => started)
ipcMain.handle('bosun:hosts', () => loadHosts(app.getPath('userData')))
ipcMain.handle('bosun:save-hosts', (_e, list: unknown) => saveHosts(app.getPath('userData'), list))
ipcMain.handle('bosun:pick-folder', async () => {
  const r = await dialog.showOpenDialog({ properties: ['openDirectory'] })
  return r.canceled ? null : (r.filePaths[0] ?? null)
})
ipcMain.handle('bosun:pick-files', async () => {
  const r = await dialog.showOpenDialog({ properties: ['openFile', 'multiSelections'] })
  return r.canceled ? [] : r.filePaths.map((path) => ({ name: basename(path), path }))
})
// Save text the app made (an export) where the owner chooses. Tests name a folder instead.
ipcMain.handle('bosun:save-text', async (_e, name: string, text: string) => {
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
ipcMain.handle('bosun:open-external', (_e, url: string) => {
  if (/^https?:/.test(url)) void shell.openExternal(url)
})
ipcMain.handle('bosun:install-service', async () => {
  const bin = daemonBinary(app.getAppPath(), process.resourcesPath)
  if (!bin) return { error: 'Could not find the bosund binary.' }
  try {
    return { path: await installService(bin, bosunHome()) }
  } catch (e) {
    return { error: (e as Error).message }
  }
})

void app.whenReady().then(() => {
  // The app is not packaged, so the Dock would show Electron's own icon.
  if (process.platform === 'darwin') app.dock?.setIcon(icon)
  createWindow()
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow()
  })
})

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin' || process.env.BOSUN_E2E) app.quit()
})
app.on('will-quit', () => {
  if (process.env.BOSUN_E2E) stopOwnDaemon()
})
