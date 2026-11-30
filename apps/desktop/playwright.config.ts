import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  globalSetup: './e2e/start-vite.ts',
  timeout: 45_000,
  expect: {
    timeout: 10_000,
  },
  fullyParallel: false,
  workers: process.env.CI ? 2 : 1,
  use: {
    headless: true,
    channel: process.env.NEXA_PLAYWRIGHT_CHANNEL === 'msedge' ? 'msedge' : undefined,
    trace: 'retain-on-failure',
    viewport: { width: 1360, height: 900 },
  },
});
