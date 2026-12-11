import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite'

// Relative asset paths: the same build is served by Vite in tests and from the app bundle on iOS.
export default defineConfig({
  base: './',
  plugins: [vue(), tailwindcss()],
  build: { outDir: 'dist', chunkSizeWarningLimit: 4000 },
})
