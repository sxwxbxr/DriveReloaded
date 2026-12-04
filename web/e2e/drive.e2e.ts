import { expect, test, type Page } from '@playwright/test'

/** Chromiums virtueller Authenticator ersetzt Touch ID / Windows Hello. */
async function addPasskeyDevice(page: Page) {
  const cdp = await page.context().newCDPSession(page)
  await cdp.send('WebAuthn.enable')
  await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  })
}

test('Einladung annehmen, Datei hochladen und ansehen, ab- und wieder anmelden', async ({ page }) => {
  await addPasskeyDevice(page)

  await test.step('Konto über die Admin-Einladung anlegen', async () => {
    await page.goto(process.env.DR_INVITE_URL!)
    await page.getByLabel('Name').fill('seya')
    await page.getByRole('button', { name: 'Passkey erstellen' }).click()
    await expect(page.getByRole('heading', { name: 'Meine Ablage' })).toBeVisible()
  })

  await test.step('Ordner anlegen und eine Textdatei hineinladen', async () => {
    await page.getByRole('button', { name: 'Neu', exact: true }).click()
    await page.getByRole('menuitem', { name: 'Neuer Ordner' }).click()
    await page.getByRole('textbox').fill('Belege')
    await page.getByRole('button', { name: 'Erstellen' }).click()
    await page.getByRole('button', { name: 'Belege', exact: true }).dblclick()
    await expect(page.getByRole('heading', { name: 'Belege' })).toBeVisible()
    await page.getByTestId('upload-files').setInputFiles({ name: 'Notiz.txt', mimeType: 'text/plain', buffer: Buffer.from('Hallo vom Pi\n') })
    await expect(page.getByRole('button', { name: 'Notiz.txt', exact: true })).toBeVisible()
  })

  await test.step('Vorschau zeigt den Inhalt', async () => {
    await page.getByRole('button', { name: 'Notiz.txt', exact: true }).dblclick()
    const preview = page.getByRole('dialog', { name: 'Notiz.txt' })
    await expect(preview).toContainText('Hallo vom Pi')
    await preview.getByRole('button', { name: 'Schliessen' }).click()
  })

  await test.step('Text bearbeiten, alte Fassung benennen und zurückholen', async () => {
    await page.getByRole('button', { name: 'Notiz.txt', exact: true }).dblclick()
    const preview = page.getByRole('dialog', { name: 'Notiz.txt' })
    await preview.getByRole('button', { name: 'Bearbeiten' }).click()
    await preview.getByRole('textbox', { name: 'Notiz.txt bearbeiten' }).fill('Zweite Fassung\n')
    await preview.getByRole('button', { name: 'Speichern' }).click()
    await expect(preview).toContainText('Zweite Fassung')
    await preview.getByRole('button', { name: 'Schliessen' }).click()

    const openVersions = async () => {
      await page.getByRole('button', { name: 'Notiz.txt', exact: true }).click({ button: 'right' })
      await page.getByRole('menuitem', { name: 'Versionen' }).click()
      return page.getByRole('dialog', { name: 'Versionen von „Notiz.txt“' })
    }
    let versions = await openVersions()
    const label = versions.getByRole('textbox', { name: /^Name der Version vom / })
    await label.fill('Erste')
    await label.press('Enter')
    await versions.getByRole('button', { name: 'Schliessen' }).click()
    versions = await openVersions()
    await expect(versions.getByRole('textbox', { name: /^Name der Version vom / })).toHaveValue('Erste')
    await versions.getByRole('button', { name: /^Version vom .* wiederherstellen$/ }).click()
    await expect(page.getByText('Version wiederhergestellt')).toBeVisible()

    await page.getByRole('button', { name: 'Notiz.txt', exact: true }).dblclick()
    await expect(page.getByRole('dialog', { name: 'Notiz.txt' })).toContainText('Hallo vom Pi')
    await page.getByRole('dialog', { name: 'Notiz.txt' }).getByRole('button', { name: 'Schliessen' }).click()
  })

  await test.step('Als Favorit merken und in der Liste finden', async () => {
    await page.getByRole('button', { name: 'Notiz.txt', exact: true }).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Zu Favoriten' }).click()
    await page.getByRole('link', { name: 'Favoriten' }).click()
    await expect(page.getByRole('button', { name: 'Notiz.txt', exact: true })).toBeVisible()
  })

  await test.step('Ordner als ZIP herunterladen', async () => {
    await page.getByRole('navigation', { name: 'Bereiche' }).getByRole('link', { name: 'Meine Ablage' }).click()
    await page.getByRole('button', { name: 'Belege', exact: true }).click({ button: 'right' })
    const download = page.waitForEvent('download')
    await page.getByRole('menuitem', { name: 'Herunterladen' }).click()
    const zip = await download
    expect(zip.suggestedFilename()).toBe('Belege.zip')
    const chunks: Buffer[] = []
    for await (const chunk of await zip.createReadStream()) chunks.push(chunk as Buffer)
    // ZIP-Dateien beginnen mit „PK“; der Eintrag Notiz.txt steht im Verzeichnis am Ende.
    const bytes = Buffer.concat(chunks)
    expect(bytes.subarray(0, 2).toString()).toBe('PK')
    expect(bytes.includes('Notiz.txt')).toBe(true)
  })

  await test.step('Foto zeigt in der Kachel ein Vorschaubild vom Server', async () => {
    // 1×1-PNG, rot
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC', 'base64')
    await page.getByTestId('upload-files').setInputFiles({ name: 'Punkt.png', mimeType: 'image/png', buffer: png })
    await page.getByRole('button', { name: 'Raster' }).click()
    const image = page.getByRole('listitem').filter({ hasText: 'Punkt.png' }).locator('img')
    // naturalWidth ist erst nach erfolgreichem Laden 1; ein 404 zeigte stattdessen das Symbol.
    await expect(image).toHaveJSProperty('naturalWidth', 1)
    await page.getByRole('button', { name: 'Liste' }).click()
  })

  await test.step('Datei über ihren Inhalt finden', async () => {
    // Der Index läuft im Hintergrund; neu suchen, bis er die Datei kennt.
    await expect(async () => {
      await page.goto('/ablage?q=hallo')
      await expect(page.getByRole('row').filter({ hasText: 'Notiz.txt' }).locator('mark')).toHaveText('Hallo', { timeout: 1000 })
    }).toPass({ timeout: 20_000 })
  })

  await test.step('Abmelden und mit dem Passkey zurück in den Ordner', async () => {
    await page.getByRole('button', { name: 'Konto seya' }).click()
    await page.getByRole('menuitem', { name: 'Abmelden' }).click()
    await page.goto('/ablage/Belege')
    await page.getByRole('button', { name: 'Mit Passkey anmelden' }).click()
    await expect(page).toHaveURL(/\/ablage\/Belege$/)
    await expect(page.getByRole('button', { name: 'Notiz.txt', exact: true })).toBeVisible()
  })
})
