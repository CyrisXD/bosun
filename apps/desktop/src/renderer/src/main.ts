import { createApp } from 'vue'
import App from './App.vue'
import { boot } from './store'
import './style.css'

// Styles that differ by system (the room kept for a Mac's window buttons) read this.
document.documentElement.dataset.platform = window.bosunShell.platform
createApp(App).mount('#app')
void boot()
