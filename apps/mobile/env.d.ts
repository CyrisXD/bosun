/// <reference types="vite/client" />
declare module '*.vue' {
  import type { DefineComponent } from 'vue'
  const component: DefineComponent<object, object, unknown>
  export default component
}

interface ImportMetaEnv {
  /** Set for a measurement build: where the app posts its timings (see docs/MOBILE-TRIAL.md). */
  readonly VITE_MEASURE_URL?: string
}
