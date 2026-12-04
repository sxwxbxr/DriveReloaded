import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { MockDriveApi } from '../../api/mock/MockDriveApi'
import { ApiError } from '../../api/types'
import { renderApp } from '../../test/renderApp'

const rowOf = async (name: string) => (await screen.findByRole('button', { name })).closest('tr')!

describe('Nutzerseite', () => {
  it('lists the drive root with folders first', async () => {
    renderApp()
    expect(await screen.findByRole('heading', { name: 'Meine Ablage' })).toBeInTheDocument()
    const names = (await screen.findAllByRole('row')).slice(1).map((row) => within(row).getAllByRole('cell')[0]!.textContent)
    expect(names.slice(0, 2)).toEqual(['Belege', 'Fotos'])
  })

  it('opens a folder on double click and shows the path', async () => {
    const { router } = renderApp()
    await userEvent.dblClick(await screen.findByRole('button', { name: 'Belege' }))
    expect(await screen.findByRole('heading', { name: 'Belege' })).toBeInTheDocument()
    const trail = screen.getByRole('navigation', { name: 'Pfad' })
    expect(within(trail).getByRole('link', { name: 'Meine Ablage' })).toHaveAttribute('href', '/ablage')
    expect(router.state.location.pathname).toBe('/ablage/Belege')
  })

  it('opens the context menu at the pointer on right click', async () => {
    renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 300, clientY: 200 })
    const menu = screen.getByRole('menu', { name: 'Aktionen für Notizen.txt' })
    expect(menu).toHaveStyle({ left: '300px', top: '200px' })
    expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual([
      'Herunterladen',
      'Zu Favoriten',
      'Teilen',
      'Umbenennen',
      'Verschieben',
      'Versionen',
      'In den Papierkorb',
    ])
  })

  it('turns an own folder into a library and asks who may see it', async () => {
    const { api } = renderApp()
    fireEvent.contextMenu(await rowOf('Steuern 2026'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'In Bibliothek umwandeln' }))
    const confirm = screen.getByRole('dialog', { name: '„Steuern 2026“ in Bibliothek umwandeln?' })
    expect(within(confirm).getByText(/verschwindet aus deiner Ablage und von deinen synchronisierten Rechnern/)).toBeInTheDocument()
    await userEvent.click(within(confirm).getByRole('button', { name: 'Weiter' }))
    const nameDialog = screen.getByRole('dialog', { name: 'In Bibliothek umwandeln' })
    expect(within(nameDialog).getByRole('textbox', { name: 'Name' })).toHaveValue('Steuern-2026')
    await userEvent.click(within(nameDialog).getByRole('button', { name: 'Umwandeln' }))

    expect(await screen.findByRole('dialog', { name: 'Mitglieder von Steuern-2026' })).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Steuern 2026' })).not.toBeInTheDocument())
    expect((await api.listLibraries()).map((l) => l.path)).toContain('@Steuern-2026')
  })

  it('names and restores an earlier version', async () => {
    renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Versionen' }))
    const dialog = screen.getByRole('dialog', { name: 'Versionen von „Notizen.txt“' })
    const name = await within(dialog).findByRole('textbox', { name: /^Name der Version vom / })
    await userEvent.type(name, ' Entwurf ')
    await userEvent.tab()
    // Nach dem Speichern bleibt die Zeile stehen, der Fokus also auf dem Knopf daneben.
    await waitFor(() => expect(within(dialog).getByText(/^.+, 3 KB$/)).toBeInTheDocument())
    expect(name).toHaveValue('Entwurf')
    expect(within(dialog).getByRole('button', { name: /^Version vom .* wiederherstellen$/ })).toHaveFocus()

    await userEvent.click(within(dialog).getByRole('button', { name: /^Version vom .* wiederherstellen$/ }))
    expect(await screen.findByText('Version wiederhergestellt')).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Versionen' }))
    // Die bisherige Fassung (4 KB) ist jetzt selbst Version, die wiederhergestellte nicht mehr.
    expect(await screen.findByText('4 KB')).toBeInTheDocument()
    expect(screen.queryByDisplayValue('Entwurf')).not.toBeInTheDocument()
  })

  it('keeps favorites in their own list and removes them there', async () => {
    renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Zu Favoriten' }))
    expect(await screen.findByText('Zu Favoriten hinzugefügt')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('link', { name: 'Favoriten' }))
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Aus Favoriten entfernen' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Notizen.txt' })).not.toBeInTheDocument())
  })

  it('shares an entry with another user by name', async () => {
    const { api } = renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Teilen' }))
    const dialog = screen.getByRole('dialog', { name: '„Notizen.txt“ teilen' })
    await userEvent.type(within(dialog).getByRole('textbox', { name: 'Nutzername' }), 'Niemand')
    await userEvent.click(within(dialog).getByRole('button', { name: 'Teilen' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Nutzer oder Eintrag nicht gefunden')

    await userEvent.clear(within(dialog).getByRole('textbox', { name: 'Nutzername' }))
    await userEvent.type(within(dialog).getByRole('textbox', { name: 'Nutzername' }), 'Mia')
    await userEvent.selectOptions(within(dialog).getByRole('combobox', { name: 'Rechte' }), 'Lesen und schreiben')
    await userEvent.click(within(dialog).getByRole('button', { name: 'Teilen' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Mit Mia geteilt')
    expect(api.shares).toEqual([expect.objectContaining({ path: 'Notizen.txt', userName: 'Mia', permission: 'write' })])
  })

  it('moves an entry to the trash and brings it back with undo', async () => {
    renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'In den Papierkorb' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Notizen.txt' })).not.toBeInTheDocument())

    await userEvent.click(await screen.findByRole('button', { name: 'Rückgängig' }))
    expect(await screen.findByRole('button', { name: 'Notizen.txt' })).toBeInTheDocument()
  })

  it('selects several entries with Ctrl and Shift and trashes them together', async () => {
    const user = userEvent.setup()
    renderApp()
    await user.click(await screen.findByRole('button', { name: 'Mietvertrag.pdf' }))
    await user.keyboard('{Control>}')
    await user.click(screen.getByRole('button', { name: 'Notizen.txt' }))
    await user.keyboard('{/Control}')
    const bar = screen.getByRole('toolbar', { name: 'Auswahl' })
    expect(bar).toHaveTextContent('2 ausgewählt')

    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    expect(screen.getByRole('menu', { name: 'Aktionen für 2 Einträge' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('menuitem', { name: '2 in den Papierkorb' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Notizen.txt' })).not.toBeInTheDocument())
    expect(screen.queryByRole('button', { name: 'Mietvertrag.pdf' })).not.toBeInTheDocument()
    expect(screen.queryByRole('toolbar', { name: 'Auswahl' })).not.toBeInTheDocument()

    await userEvent.click(await screen.findByRole('button', { name: 'Rückgängig' }))
    expect(await screen.findByRole('button', { name: 'Notizen.txt' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Mietvertrag.pdf' })).toBeInTheDocument()
  })

  it('selects a range with Shift', async () => {
    const user = userEvent.setup()
    renderApp()
    await user.click(await screen.findByRole('button', { name: 'Belege' }))
    await user.keyboard('{Shift>}')
    await user.click(screen.getByRole('button', { name: 'Projekte' }))
    await user.keyboard('{/Shift}')
    expect(screen.getByRole('toolbar', { name: 'Auswahl' })).toHaveTextContent('3 ausgewählt')
    await userEvent.click(screen.getByRole('button', { name: 'Auswahl aufheben' }))
    expect(screen.queryByRole('toolbar', { name: 'Auswahl' })).not.toBeInTheDocument()
  })

  it('moves an entry into another folder and back with undo', async () => {
    const { api } = renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Verschieben' }))
    const dialog = screen.getByRole('dialog', { name: '„Notizen.txt“ verschieben' })
    expect(within(dialog).getByRole('button', { name: 'Hierher verschieben' })).toBeDisabled()
    await userEvent.click(await within(dialog).findByRole('button', { name: 'Belege' }))
    await userEvent.click(within(dialog).getByRole('button', { name: 'Hierher verschieben' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Verschoben')
    expect((await api.listFolder('Belege')).map((e) => e.name)).toContain('Notizen.txt')

    await userEvent.click(screen.getByRole('button', { name: 'Rückgängig' }))
    expect(await screen.findByRole('button', { name: 'Notizen.txt' })).toBeInTheDocument()
  })

  it('does not move a folder into itself', async () => {
    renderApp()
    fireEvent.contextMenu(await rowOf('Belege'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Verschieben' }))
    const dialog = screen.getByRole('dialog', { name: '„Belege“ verschieben' })
    expect(await within(dialog).findByRole('button', { name: 'Belege' })).toBeDisabled()
  })

  it('renames through the dialog and reports a taken name', async () => {
    renderApp()
    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Umbenennen' }))
    const input = screen.getByRole('textbox', { name: 'Name' })

    await userEvent.clear(input)
    await userEvent.type(input, 'Mietvertrag.pdf{Enter}')
    expect(await screen.findByRole('alert')).toHaveTextContent('Name bereits vorhanden')

    await userEvent.clear(input)
    await userEvent.type(input, 'Ideen.txt{Enter}')
    expect(await screen.findByRole('button', { name: 'Ideen.txt' })).toBeInTheDocument()
  })

  it('restores from the trash', async () => {
    const { api } = renderApp('/papierkorb')
    const notes = (await api.listFolder('')).find((e) => e.name === 'Notizen.txt')!
    await api.moveToTrash(notes)
    await userEvent.click(screen.getByRole('link', { name: 'Meine Ablage' }))
    await userEvent.click(await screen.findByRole('link', { name: 'Papierkorb' }))

    fireEvent.contextMenu(await rowOf('Notizen.txt'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'Wiederherstellen' }))
    expect(await screen.findByLabelText('Leer')).toBeInTheDocument()
  })

  it('searches across folders', async () => {
    renderApp()
    await userEvent.type(await screen.findByRole('searchbox', { name: 'In Drive suchen' }), 'velo')
    expect(await screen.findByRole('heading', { name: 'Suchergebnisse' })).toBeInTheDocument()
    expect(await screen.findByRole('button', { name: 'Quittung Velo.pdf' })).toBeInTheDocument()
  })

  it('groups photos by the month they were taken, newest first', async () => {
    const photo = (name: string, takenOn: string) => ({ id: name, name, path: `Fotos/${name}`, isDir: false, size: 1, modified: 0, mime: 'image/jpeg', takenOn })
    const listed = vi
      .spyOn(MockDriveApi.prototype, 'listPhotos')
      .mockResolvedValue([photo('Strand.jpg', '2026-08-14'), photo('Berg.jpg', '2026-08-02'), photo('Schnee.jpg', '2025-12-24')])
    renderApp('/fotos')
    const august = await screen.findByRole('region', { name: 'August 2026' })
    expect(within(august).getAllByRole('listitem').map((li) => li.textContent)).toEqual(['Strand.jpg', 'Berg.jpg'])
    expect(within(screen.getByRole('region', { name: 'Dezember 2025' })).getByText('Schnee.jpg')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Liste' })).toBeNull()
    listed.mockRestore()
  })

  it('finds files by their content and shows where the word occurs', async () => {
    renderApp()
    await userEvent.type(await screen.findByRole('searchbox', { name: 'In Drive suchen' }), 'belege')
    const hit = (await screen.findByRole('button', { name: 'Krankenkasse November.pdf' })).closest('tr')!
    expect(hit).toHaveTextContent('Mock-Inhalt von Belege/Krankenkasse November.pdf')
    expect(within(hit).getByText('Belege', { selector: 'mark' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Belege' }).closest('tr')!.querySelector('p')).toBeNull()
  })

  it('still finds files by name when the content search fails', async () => {
    const failing = vi.spyOn(MockDriveApi.prototype, 'searchContent').mockRejectedValue(new ApiError('internal', 'Index kaputt'))
    renderApp('/ablage?q=velo')
    expect(await screen.findByRole('button', { name: 'Quittung Velo.pdf' })).toBeInTheDocument()
    expect(failing).toHaveBeenCalled()
    failing.mockRestore()
  })

  it('creates a folder in the open folder', async () => {
    renderApp('/ablage/Belege')
    await userEvent.click(await screen.findByRole('button', { name: 'Neu' }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Neuer Ordner' }))
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), '{Control>}a{/Control}Archiv{Enter}')
    expect(await screen.findByRole('button', { name: 'Archiv' })).toBeInTheDocument()
  })

  it('switches to the grid and remembers it', async () => {
    renderApp()
    await userEvent.click(await screen.findByRole('button', { name: 'Raster' }))
    expect(await screen.findByRole('list', { name: 'Dateien' })).toBeInTheDocument()
    expect(localStorage.getItem('drivereloaded.layout')).toBe('grid')
    localStorage.clear()
  })

  it('shows thumbnails on photo tiles and falls back to the icon when one fails', async () => {
    renderApp('/ablage/Fotos')
    await userEvent.click(await screen.findByRole('button', { name: 'Raster' }))
    const tile = (await screen.findByRole('button', { name: 'Schnee.jpg' })).closest('li')!
    const image = tile.querySelector('img')!
    expect(image).toHaveAttribute('src', expect.stringMatching(/^data:image\/svg\+xml/))
    fireEvent.error(image)
    expect(tile.querySelector('img')).toBeNull()
    expect(tile.querySelector('svg')).not.toBeNull()
    localStorage.clear()
  })

  it('opens a library and leads back to the libraries in the path', async () => {
    const { router } = renderApp('/bibliotheken')
    await userEvent.dblClick(await screen.findByRole('button', { name: 'Documents' }))
    expect(router.state.location.pathname).toBe('/ablage/%40Documents')
    expect(await screen.findByRole('heading', { name: 'Documents' })).toBeInTheDocument()
    expect(await screen.findByText('Steuererklärung 2025.pdf')).toBeInTheDocument()
    await userEvent.click(within(screen.getByRole('navigation', { name: 'Pfad' })).getByRole('link', { name: 'Bibliotheken' }))
    expect(router.state.location.pathname).toBe('/bibliotheken')
  })

  it('deletes inside a library without offering undo', async () => {
    renderApp('/ablage/%40Documents')
    fireEvent.contextMenu(await rowOf('Steuererklärung 2025.pdf'), { clientX: 10, clientY: 10 })
    await userEvent.click(screen.getByRole('menuitem', { name: 'In den Papierkorb' }))
    expect(await screen.findByText('Gelöscht')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Rückgängig' })).not.toBeInTheDocument()
  })

  it('lists entries shared with me and opens a shared folder', async () => {
    const { router } = renderApp('/geteilt')
    expect(await screen.findByRole('button', { name: 'Ferien Tessin.jpg' })).toBeInTheDocument()
    await userEvent.dblClick(screen.getByRole('button', { name: 'Rezepte' }))
    expect(router.state.location.pathname).toBe('/ablage/~Mia/Rezepte')
    expect(await screen.findByRole('heading', { name: 'Rezepte' })).toBeInTheDocument()
    expect(await screen.findByText('Zopf.txt')).toBeInTheDocument()
    await userEvent.click(within(screen.getByRole('navigation', { name: 'Pfad' })).getByRole('link', { name: 'Geteilt' }))
    expect(router.state.location.pathname).toBe('/geteilt')
  })

  it('keeps libraries out of the own drive root', async () => {
    renderApp('/ablage')
    await screen.findByText('Notizen.txt')
    expect(screen.queryByText('Documents')).not.toBeInTheDocument()
  })

  it('asks before an upload replaces a file of the same name', async () => {
    renderApp('/ablage')
    await screen.findByText('Notizen.txt')
    const file = new File(['neu'], 'Notizen.txt')
    Object.defineProperty(file, 'webkitRelativePath', { value: '' })
    await userEvent.upload(screen.getByTestId('upload-files'), file)
    const dialog = await screen.findByRole('dialog', { name: '„Notizen.txt“ ist schon vorhanden' })
    await userEvent.click(within(dialog).getByRole('button', { name: 'Beide behalten' }))
    expect(await screen.findByText('Notizen (2).txt', {}, { timeout: 3000 })).toBeInTheDocument()
  })

  it('opens with a single tap on touch screens', async () => {
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query === '(pointer: coarse)' }))
    try {
      renderApp()
      await userEvent.click(await screen.findByRole('button', { name: 'Notizen.txt' }))
      expect(screen.getByRole('dialog', { name: 'Notizen.txt' })).toBeInTheDocument()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('selects by long press on touch screens and then taps to add more', async () => {
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query === '(pointer: coarse)' }))
    try {
      renderApp()
      const row = await rowOf('Notizen.txt')
      fireEvent.pointerDown(row, { pointerType: 'touch', clientX: 5, clientY: 5 })
      const bar = await screen.findByRole('toolbar', { name: 'Auswahl' }, { timeout: 2000 })
      expect(within(bar).getByText('1 ausgewählt')).toBeInTheDocument()
      // Android meldet dazu noch ein contextmenu, das kein Menü öffnen darf; der folgende Klick öffnet nichts.
      fireEvent.contextMenu(row)
      fireEvent.pointerUp(row, { pointerType: 'touch' })
      fireEvent.click(within(row).getByRole('button', { name: 'Notizen.txt' }))
      expect(screen.queryByRole('menu')).not.toBeInTheDocument()
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument()

      await userEvent.click(screen.getByRole('button', { name: 'Belege' }))
      expect(within(bar).getByText('2 ausgewählt')).toBeInTheDocument()
      expect(screen.getByRole('heading', { name: 'Meine Ablage' })).toBeInTheDocument()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('offers the actions menu on grid tiles', async () => {
    renderApp()
    await userEvent.click(await screen.findByRole('button', { name: 'Raster' }))
    await userEvent.click(screen.getByRole('button', { name: 'Aktionen für Notizen.txt' }))
    expect(screen.getByRole('menu', { name: 'Aktionen für Notizen.txt' })).toBeInTheDocument()
    localStorage.clear()
  })

  it('uploads files dropped onto the file area into the open folder', async () => {
    renderApp('/ablage/Belege')
    const main = (await screen.findByRole('heading', { name: 'Belege' })).closest('main')!
    const file = new File(['x'], 'Quittung.pdf')
    const entry = { isFile: true, isDirectory: false, fullPath: '/Quittung.pdf', file: (ok: (f: File) => void) => ok(file) }
    const dataTransfer = { types: ['Files'], items: [{ kind: 'file', webkitGetAsEntry: () => entry }], dropEffect: 'none' }
    fireEvent.dragOver(main, { dataTransfer })
    fireEvent.drop(main, { dataTransfer })
    expect(await screen.findByText('Quittung.pdf', { selector: 'td *' }, { timeout: 3000 })).toBeInTheDocument()
  })

  it('says so when the server is in maintenance', async () => {
    const list = vi.spyOn(MockDriveApi.prototype, 'listFolder').mockRejectedValue(new ApiError('maintenance', 'Wartung'))
    try {
      renderApp()
      expect(await screen.findByRole('alert')).toHaveTextContent('Wartung, bitte später erneut versuchen')
    } finally {
      list.mockRestore()
    }
  })

  it('searches once after a typing pause, not per letter', async () => {
    const { router } = renderApp()
    const box = await screen.findByRole('searchbox', { name: 'In Drive suchen' })
    await userEvent.type(box, 'velo')
    expect(router.state.location.search).toBe('')
    await waitFor(() => expect(router.state.location.search).toBe('?q=velo'))
  })
})
