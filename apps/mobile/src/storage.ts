// Where the phone keeps its hosts. Each entry holds this phone's token for one host, so on iOS it
// goes in the Keychain (through the secure storage plugin). In a browser (tests, `pnpm dev`)
// there is no Keychain and localStorage stands in.
import { Capacitor } from '@capacitor/core'

export interface SavedHost {
  key: string
  url: string
  token: string
}

const KEY = 'bosun.hosts'
const native = Capacitor.isNativePlatform()

export async function loadHosts(): Promise<SavedHost[]> {
  try {
    if (!native) return JSON.parse(localStorage.getItem(KEY) ?? '[]') as SavedHost[]
    const { SecureStoragePlugin } = await import('capacitor-secure-storage-plugin')
    // The plugin rejects when the key is not there yet.
    const got = await SecureStoragePlugin.get({ key: KEY }).catch(() => null)
    return got ? (JSON.parse(got.value) as SavedHost[]) : []
  } catch {
    return []
  }
}

export async function saveHosts(hosts: SavedHost[]): Promise<void> {
  const value = JSON.stringify(hosts)
  if (!native) {
    localStorage.setItem(KEY, value)
    return
  }
  const { SecureStoragePlugin } = await import('capacitor-secure-storage-plugin')
  await SecureStoragePlugin.set({ key: KEY, value })
}

/** Scan a QR code with the camera. Null when there is no camera to use or the owner backs out. */
export async function scanQr(): Promise<string | null> {
  if (!native) return null
  const { CapacitorBarcodeScanner, CapacitorBarcodeScannerTypeHint } = await import('@capacitor/barcode-scanner')
  try {
    const result = await CapacitorBarcodeScanner.scanBarcode({ hint: CapacitorBarcodeScannerTypeHint.QR_CODE, scanInstructions: 'Point at the code in Settings, Hosts on your computer' })
    return result.ScanResult || null
  } catch {
    return null
  }
}

export const canScan = native
