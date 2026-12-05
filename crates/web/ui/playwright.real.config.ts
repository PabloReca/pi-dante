import { defineConfig } from '@playwright/test'

// Against the real binaries (PI_DANTE_BIN=<target/release>, Linux), through a name that is not
// localhost: the page must work where the browser does not treat it as a secure context.
export default defineConfig({
  testDir: 'e2e-real',
  globalSetup: './e2e-real/setup.ts',
  workers: 1,
  timeout: 90_000,
  use: {
    baseURL: 'http://pi-dante.test:8811',
    locale: 'en-US',
    trace: 'retain-on-failure',
    launchOptions: { args: ['--host-resolver-rules=MAP pi-dante.test 127.0.0.1'] },
  },
})
