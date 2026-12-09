import { expect, test } from '@playwright/test'

// Pläne werden unter Mitschülern als Text weitergegeben; ein eingefügter Plan darf kein HTML einschleusen.
test('Lernplaner: eingefügter Plan schleust kein HTML ein', async ({ page }) => {
  await page.goto('/lernen/#planer')
  await page.locator('#gen').click()
  const plan = await page.evaluate(() => JSON.parse(localStorage.getItem('lernplaner.v1')!))

  const payload = '"><img src=x onerror="window.pwned=1">'
  plan.start = payload
  plan.hours[0] = payload
  const subject = Object.keys(plan.subjects)[0]
  plan.subjects[subject].exam = payload
  plan.subjects[subject].time = payload
  plan.blocks.find((b: { kind: string }) => b.kind !== 'exam').c = payload

  await page.goto('/lernen/#plan')
  await page.locator('#imp').click()
  await page.locator('#impT').fill(JSON.stringify(plan))
  await page.getByRole('button', { name: 'Laden' }).click()
  for (const view of ['#plan', '#planer', '#uebersicht']) {
    await page.goto(`/lernen/${view}`)
    await expect(page.locator('#view')).not.toBeEmpty()
  }
  expect(await page.evaluate(() => (globalThis as { pwned?: number }).pwned)).toBeUndefined()
  await expect(page.locator('img[src="x"]')).toHaveCount(0)
})
