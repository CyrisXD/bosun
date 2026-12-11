import { Capacitor } from '@capacitor/core'
import { createApp } from 'vue'
import App from './App.vue'
import { boot } from './store'
import './style.css'

// Keep the app as tall as what is visible. When the keyboard opens the visual viewport shrinks,
// and the composer rides on top of the keyboard instead of hiding under it.
const vv = window.visualViewport
/** The keyboard's height as the native side reports it (0 in a browser, where the visual viewport says it). */
let keyboard = 0
function fit(): void {
  const visible = Math.min(vv ? vv.height : window.innerHeight, window.innerHeight - keyboard)
  document.documentElement.style.setProperty('--vvh', `${Math.round(visible)}px`)
  // With the keyboard up there is no home indicator under the composer, so its gap goes.
  document.documentElement.classList.toggle('keyboard', window.innerHeight - visible > 120)
  // iOS scrolls the page to show a focused field; the app lays itself out instead.
  if (window.scrollY) window.scrollTo(0, 0)
}
vv?.addEventListener('resize', fit)
vv?.addEventListener('scroll', fit)
window.addEventListener('resize', fit)
fit()

if (Capacitor.isNativePlatform()) {
  void import('@capacitor/keyboard')
    .then(({ Keyboard }) => {
      // iOS puts a bar with arrows and a tick over the keyboard in a web view; a chat has no use for it.
      void Keyboard.setAccessoryBarVisible({ isVisible: false })
      // The web view keeps its size (capacitor.config.ts); the page makes room itself, in step
      // with the keyboard's own slide.
      const set = (height: number): void => {
        keyboard = height
        fit()
      }
      void Keyboard.addListener('keyboardWillShow', (info) => set(info.keyboardHeight))
      void Keyboard.addListener('keyboardWillHide', () => set(0))
    })
    .catch(() => {})
}

createApp(App).mount('#app')
void boot()
