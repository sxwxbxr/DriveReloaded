import { defineConfig, devices } from '@playwright/test'

export const E2E_ORIGIN = 'http://localhost:8090'

export default defineConfig({
  testDir: 'e2e',
  testMatch: '*.e2e.ts',
  globalSetup: './e2e/server.ts',
  // Ein Server, eine Admin-Einladung: die Abläufe bauen aufeinander auf.
  workers: 1,
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? 'github' : 'list',
  use: { ...devices['Desktop Chrome'], baseURL: E2E_ORIGIN, trace: 'off' },
})
