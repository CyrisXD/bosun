import { contextBridge } from 'electron'

contextBridge.exposeInMainWorld('bosunShell', { platform: process.platform })
