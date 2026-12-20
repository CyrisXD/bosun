import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'electron-vite'
import { readFileSync } from 'node:fs'

const version = (JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8')) as { version: string }).version
const define = { __APP_VERSION__: JSON.stringify(version) }

export default defineConfig({
  // electron-updater is bundled into the main process: the packaged app ships no node_modules.
  main: { define },
  preload: { define },
  // `<webview>` is Electron's element (the browser pane), not a Vue component.
  renderer: { define, plugins: [vue({ template: { compilerOptions: { isCustomElement: (tag) => tag === 'webview' } } }), tailwindcss()] },
})
