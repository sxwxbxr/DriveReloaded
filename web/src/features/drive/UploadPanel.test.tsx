import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { UploadPanel } from './UploadPanel'
import type { UploadItem } from './useUploads'

const item = (id: number, patch: Partial<UploadItem>): UploadItem => ({ id, name: `${id}.txt`, loaded: 0, total: 10, status: 'running', ...patch })

function show(items: UploadItem[]) {
  const onRetry = vi.fn()
  render(<UploadPanel items={items} onCancel={vi.fn()} onRetry={onRetry} onClose={vi.fn()} />)
  return onRetry
}

describe('UploadPanel', () => {
  it('counts running files with the right verb', () => {
    show([item(1, {}), item(2, {})])
    expect(screen.getByText('2 Dateien werden hochgeladen')).toBeInTheDocument()
  })

  it('shows a file waiting for its next attempt', () => {
    show([item(1, { retry: 1 })])
    expect(screen.getByText('1 Datei wird hochgeladen')).toBeInTheDocument()
    expect(screen.getByText('Wird erneut versucht…')).toBeInTheDocument()
  })

  it('retries one or all failed files', async () => {
    const failed = { status: 'failed' as const, error: 'Keine Verbindung', retriable: true }
    const onRetry = show([item(1, failed), item(2, failed), item(3, { status: 'failed', error: 'Zu gross' })])
    expect(screen.getByText('3 Dateien fehlgeschlagen')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: '2.txt erneut versuchen' }))
    expect(onRetry).toHaveBeenLastCalledWith([2])
    await userEvent.click(screen.getByRole('button', { name: 'Alle erneut versuchen' }))
    expect(onRetry).toHaveBeenLastCalledWith([1, 2])
    expect(screen.queryByRole('button', { name: '3.txt erneut versuchen' })).not.toBeInTheDocument()
  })

  it('shows only the failed files on request', async () => {
    show([item(1, { status: 'done', loaded: 10 }), item(2, { status: 'failed', error: 'Keine Verbindung zum Server', retriable: true })])
    expect(screen.getByText('1.txt')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Nur fehlgeschlagene' }))
    expect(screen.queryByText('1.txt')).not.toBeInTheDocument()
    expect(screen.getByTitle('2.txt')).toBeInTheDocument()
  })

  it('names files that were already there', () => {
    show([item(1, { status: 'done', loaded: 10 }), item(2, { status: 'done', loaded: 10, unchanged: true })])
    expect(screen.getByText('1 Datei hochgeladen, 1 unverändert')).toBeInTheDocument()
    expect(screen.getByText('Unverändert, übersprungen')).toBeInTheDocument()
  })
})
