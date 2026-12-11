import { _electron as electron, expect, test } from '@playwright/test'
import { join } from 'node:path'

test('the app opens a window', async () => {
  const app = await electron.launch({
    args: [join(import.meta.dirname, '../out/main/index.js')],
    env: { ...process.env, BOSUN_E2E: '1' },
  })
  const page = await app.firstWindow()
  await expect(page.locator('#app')).not.toBeEmpty()
  await page.screenshot({ path: join(import.meta.dirname, '../../../docs/screenshots/m0-window.png') })
  await app.close()
})
