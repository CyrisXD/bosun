import type { CapacitorConfig } from '@capacitor/cli'
import { KeyboardResize } from '@capacitor/keyboard'

const config: CapacitorConfig = {
  appId: 'dev.bosun.mobile',
  appName: 'Bosun',
  webDir: 'dist',
  ios: {
    // The page handles the safe areas itself (viewport-fit=cover).
    contentInset: 'never',
    backgroundColor: '#0b0c0e',
  },
  plugins: {
    // The page lays itself out around the keyboard (src/main.ts), so the web view is left alone.
    Keyboard: { resize: KeyboardResize.None },
  },
}

export default config
