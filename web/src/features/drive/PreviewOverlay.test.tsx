import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ApiError, type DriveEntry } from '../../api/types'
import { PreviewOverlay } from './PreviewOverlay'
import { TEXT_PREVIEW_BYTES, previewKind } from './preview'

function entry(name: string, mime?: string): DriveEntry {
  return { id: name, name, path: name, isDir: false, size: 1, modified: 0, mime, rev: 'r1' }
}

function show(file: DriveEntry) {
  return render(<PreviewOverlay entry={file} src="/api/files/content" onDownload={vi.fn()} onClose={vi.fn()} />)
}

describe('previewKind', () => {
  it('maps mime types to the preview', () => {
    expect(previewKind('image/png')).toBe('image')
    expect(previewKind('video/mp4')).toBe('video')
    expect(previewKind('audio/mpeg')).toBe('audio')
    expect(previewKind('application/pdf')).toBe('pdf')
    expect(previewKind('text/markdown')).toBe('text')
    expect(previewKind('application/json')).toBe('text')
    expect(previewKind('application/vnd.openxmlformats-officedocument.wordprocessingml.document')).toBe('word')
    expect(previewKind('application/zip')).toBe('none')
    expect(previewKind(undefined)).toBe('none')
  })
})

describe('PreviewOverlay', () => {
  afterEach(() => vi.unstubAllGlobals())

  it('shows images and falls back to the icon when they fail', () => {
    const { container } = show(entry('Foto.jpg', 'image/jpeg'))
    const image = screen.getByRole('img', { name: 'Foto.jpg' })
    expect(image).toHaveAttribute('src', '/api/files/content')
    fireEvent.error(image)
    expect(container.querySelector('img[src]')).toBeNull()
    expect(container.querySelector('[class*="placeholder"]')).not.toBeNull()
  })

  it('plays video and falls back to the icon for unknown formats', () => {
    const { container } = show(entry('Film.mkv', 'video/x-matroska'))
    const video = container.querySelector('video')!
    expect(video).toHaveAttribute('src', '/api/files/content')
    expect(video).toHaveAttribute('controls')
    fireEvent.error(video)
    expect(container.querySelector('video')).toBeNull()
  })

  it('plays audio', () => {
    const { container } = show(entry('Lied.mp3', 'audio/mpeg'))
    expect(container.querySelector('audio')).toHaveAttribute('src', '/api/files/content')
  })

  it('embeds PDFs', () => {
    show(entry('Vertrag.pdf', 'application/pdf'))
    expect(screen.getByTitle('Vertrag.pdf')).toHaveAttribute('src', '/api/files/content')
  })

  it('loads only the beginning of text files', async () => {
    const long = 'a'.repeat(TEXT_PREVIEW_BYTES + 10)
    const fetch = vi.fn().mockResolvedValue(new Response(long))
    vi.stubGlobal('fetch', fetch)
    show(entry('Notiz.txt', 'text/plain'))
    const text = await screen.findByLabelText('Notiz.txt', { selector: 'pre' })
    expect(text.textContent).toHaveLength(TEXT_PREVIEW_BYTES)
    expect(fetch).toHaveBeenCalledWith('/api/files/content', { headers: { Range: `bytes=0-${TEXT_PREVIEW_BYTES - 1}` } })
  })

  it('shows the icon when the text cannot be loaded', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(null, { status: 404 })))
    const { container } = show(entry('Notiz.txt', 'text/plain'))
    await vi.waitFor(() => expect(container.querySelector('[class*="placeholder"]')).not.toBeNull())
    expect(container.querySelector('pre')).toBeNull()
  })

  it('edits text and saves it', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('alt')))
    const onSave = vi.fn().mockRejectedValueOnce(new ApiError('precondition_failed', 'x')).mockResolvedValue(undefined)
    render(<PreviewOverlay entry={entry('Notiz.md', 'text/markdown')} src="/c" onDownload={vi.fn()} onClose={vi.fn()} onSave={onSave} />)
    await userEvent.click(await screen.findByRole('button', { name: 'Bearbeiten' }))
    const box = screen.getByRole('textbox', { name: 'Notiz.md bearbeiten' })
    await userEvent.clear(box)
    await userEvent.type(box, 'neu')
    await userEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Inzwischen geändert')
    await userEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    expect(onSave).toHaveBeenLastCalledWith('neu')
    await vi.waitFor(() => expect(screen.queryByRole('textbox')).not.toBeInTheDocument())
  })

  it('does not offer editing for a text that was cut off', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('a')))
    const big = { ...entry('Log.txt', 'text/plain'), size: TEXT_PREVIEW_BYTES + 1 }
    render(<PreviewOverlay entry={big} src="/c" onDownload={vi.fn()} onClose={vi.fn()} onSave={vi.fn()} />)
    await screen.findByLabelText('Log.txt', { selector: 'pre' })
    expect(screen.queryByRole('button', { name: 'Bearbeiten' })).not.toBeInTheDocument()
  })

  it('asks before closing with unsaved changes', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('alt')))
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false)
    const onClose = vi.fn()
    render(<PreviewOverlay entry={entry('Notiz.txt', 'text/plain')} src="/c" onDownload={vi.fn()} onClose={onClose} onSave={vi.fn()} />)
    await userEvent.click(await screen.findByRole('button', { name: 'Bearbeiten' }))
    await userEvent.type(screen.getByRole('textbox'), '!')
    await userEvent.click(screen.getByRole('button', { name: 'Schliessen' }))
    expect(confirm).toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
  })

  it('shows PowerPoint slides as text and images', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('pptx')))
    const box = { x: 0, y: 0, w: 1, h: 0.2 }
    vi.doMock('./pptx', () => ({
      readDeck: async () => ({ ratio: 16 / 9, slides: [{ background: '#ffffff', items: [{ kind: 'text', box, paragraphs: [{ text: '<b>Plan</b>', size: 0.04, bold: true, align: 'left', color: '#000000' }] }] }] }),
    }))
    show(entry('Plan.pptx', 'application/vnd.openxmlformats-officedocument.presentationml.presentation'))
    const slide = await screen.findByRole('region', { name: 'Folie 1 von 1' })
    expect(slide).toHaveTextContent('<b>Plan</b>')
    expect(slide.querySelector('b')).toBeNull()
  })

  it('shows Word documents in a sandboxed frame', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('docx')))
    vi.doMock('docx-preview', () => ({
      renderAsync: async (_blob: Blob, body: HTMLElement, styles: HTMLElement) => {
        styles.innerHTML = '<style>p{}</style>'
        body.innerHTML = '<section><p>Hallo</p></section>'
      },
    }))
    show(entry('Brief.docx', 'application/vnd.openxmlformats-officedocument.wordprocessingml.document'))
    const frame = await screen.findByTitle('Brief.docx')
    expect(frame).toHaveAttribute('sandbox', '')
    expect(frame.getAttribute('srcdoc')).toContain('<p>Hallo</p>')
    expect(frame.getAttribute('srcdoc')).toContain("default-src 'none'")
  })
})
