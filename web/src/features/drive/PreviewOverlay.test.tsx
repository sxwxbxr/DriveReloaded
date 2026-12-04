import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { DriveEntry } from '../../api/types'
import { PreviewOverlay } from './PreviewOverlay'
import { TEXT_PREVIEW_BYTES, previewKind } from './preview'

function entry(name: string, mime?: string): DriveEntry {
  return { id: name, name, path: name, isDir: false, size: 1, modified: 0, mime }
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
