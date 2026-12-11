/// <reference types="vite/client" />
/// <reference types="electron-vite/node" />
declare module '*.vue' {
  import type { DefineComponent } from 'vue'
  const component: DefineComponent<object, object, unknown>
  export default component
}

interface Window {
  bosunShell: import('./src/preload/index').BosunShell
}
