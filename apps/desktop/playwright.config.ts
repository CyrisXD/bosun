import { defineConfig } from '@playwright/test'

// Each test launches its own app and daemon (a temp BOSUN_HOME, port 0), so tests run in parallel,
// those of one file too (a file whose tests share state says `mode: 'serial'`).
// E2E_WORKERS=1 runs them one at a time.
export default defineConfig({
  testDir: 'e2e',
  fullyParallel: true,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  workers: Number(process.env.E2E_WORKERS ?? 6),
  // One retry for a rare timing miss under load; Playwright reports such a test as flaky, not passed.
  retries: 1,
  reporter: [['list']],
})
