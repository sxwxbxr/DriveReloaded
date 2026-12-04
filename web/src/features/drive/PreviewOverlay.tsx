import { useEffect, useRef, useState } from 'react'
import type { DriveEntry } from '../../api/types'
import { errorMessage } from '../../shared/lib/errorMessage'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import styles from './PreviewOverlay.module.css'
import { loadDeck, loadSheets, loadText, OFFICE_PREVIEW_BYTES, previewKind, renderWord, TEXT_PREVIEW_BYTES } from './preview'
import { SheetView } from './SheetView'
import { SlideView } from './SlideView'

interface PreviewOverlayProps {
  entry: DriveEntry
  src: string
  onDownload: () => void
  onClose: () => void
  /** Speichert neuen Text als neue Fassung; fehlt, wenn der Eintrag hier nicht geändert werden darf. */
  onSave?: (text: string) => Promise<void>
}

/** Vollbild-Vorschau für Bilder, Video, Audio, PDF und Text; alles andere zeigt das Symbol. */
export function PreviewOverlay({ entry, src, onDownload, onClose, onSave }: PreviewOverlayProps) {
  // Ungespeicherte Änderungen gehen beim Schliessen nicht still verloren.
  const dirty = useRef(false)
  const close = () => {
    if (!dirty.current || window.confirm('Änderungen verwerfen?')) onClose()
  }
  const closeRef = useRef(close)
  useEffect(() => {
    closeRef.current = close
  })
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === 'Escape' && closeRef.current()
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  return (
    <div role="dialog" aria-modal="true" aria-label={entry.name} className={styles.overlay}>
      <div className={styles.bar}>
        <IconButton icon="close" label="Schliessen" size="l" className={styles.button} onClick={close} autoFocus />
        <span className={styles.name}>{entry.name}</span>
        <IconButton icon="download" label="Herunterladen" size="l" className={styles.download} onClick={onDownload} />
      </div>
      <div className={styles.stage}>
        <Content entry={entry} src={src} onSave={onSave} onDirty={(value) => (dirty.current = value)} />
      </div>
    </div>
  )
}

interface ContentProps {
  entry: DriveEntry
  src: string
  onSave?: (text: string) => Promise<void>
  onDirty: (dirty: boolean) => void
}

function Content({ entry, src, onSave, onDirty }: ContentProps) {
  const [failed, setFailed] = useState(false)
  const kind = failed ? 'none' : previewKind(entry.mime)
  if (kind === 'image') return <img className={styles.image} src={src} alt={entry.name} onError={() => setFailed(true)} />
  // Der Browser lädt per Range nur, was er abspielt; kann er das Format nicht, bleibt das Symbol.
  if (kind === 'video') return <video className={styles.image} src={src} controls autoPlay aria-label={entry.name} onError={() => setFailed(true)} />
  if (kind === 'audio') return <audio className={styles.audio} src={src} controls autoPlay aria-label={entry.name} onError={() => setFailed(true)} />
  if (kind === 'word' && entry.size <= OFFICE_PREVIEW_BYTES) return <WordContent entry={entry} src={src} />
  if (kind === 'excel' && entry.size <= OFFICE_PREVIEW_BYTES) return <ExcelContent entry={entry} src={src} />
  if (kind === 'powerpoint' && entry.size <= OFFICE_PREVIEW_BYTES) return <PowerPointContent entry={entry} src={src} />
  if (kind === 'pdf') return <iframe className={styles.frame} src={src} title={entry.name} />
  // Nur ganz geladene Texte sind bearbeitbar, sonst würde der abgeschnittene Rest beim Speichern fehlen.
  const editable = onSave && entry.rev && entry.size <= TEXT_PREVIEW_BYTES ? onSave : undefined
  if (kind === 'text') return <TextContent entry={entry} src={src} onSave={editable} onDirty={onDirty} />
  return <Placeholder entry={entry} />
}

function Placeholder({ entry }: { entry: DriveEntry }) {
  return (
    <div className={styles.placeholder}>
      <EntryIcon entry={entry} size={96} />
    </div>
  )
}

function TextContent({ entry, src, onSave, onDirty }: ContentProps) {
  const [text] = useLoad(() => loadText(src), src)
  const [draft, setDraft] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string>()
  if (text.status === 'error') return <Placeholder entry={entry} />
  if (text.status !== 'ready') return null

  const edit = (value: string | null) => {
    setDraft(value)
    setError(undefined)
    onDirty(value !== null && value !== text.data)
  }
  const save = async () => {
    if (draft === null || !onSave) return
    setSaving(true)
    try {
      await onSave(draft)
      edit(null)
    } catch (failure) {
      setError(errorMessage(failure, 'Speichern fehlgeschlagen'))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className={styles.textPane}>
      {draft === null ? (
        <pre className={styles.text} tabIndex={0} aria-label={entry.name}>
          {text.data}
        </pre>
      ) : (
        <textarea className={styles.text} aria-label={`${entry.name} bearbeiten`} value={draft} autoFocus spellCheck={false} onChange={(e) => edit(e.target.value)} />
      )}
      {onSave && (
        <div className={styles.editBar}>
          {error && (
            <p role="alert" className={styles.error}>
              {error}
            </p>
          )}
          {draft === null ? (
            <Button onClick={() => edit(text.data)}>Bearbeiten</Button>
          ) : (
            <>
              <Button disabled={saving} onClick={() => edit(null)}>
                Abbrechen
              </Button>
              <Button variant="primary" disabled={saving || draft === text.data} onClick={save}>
                Speichern
              </Button>
            </>
          )}
        </div>
      )}
    </div>
  )
}

function WordContent({ entry, src }: { entry: DriveEntry; src: string }) {
  const [html] = useLoad(() => renderWord(src), src)
  if (html.status === 'error') return <Placeholder entry={entry} />
  if (html.status !== 'ready') return <div className={styles.placeholder} aria-busy="true" />
  // sandbox ohne Rechte: keine Skripte, eigener Ursprung, Links in der Datei bleiben wirkungslos.
  return <iframe className={styles.frame} sandbox="" srcDoc={html.data} title={entry.name} />
}

/** Zellen gehen als Text durch React, deshalb ohne iframe: nichts aus der Datei wird als HTML ausgeführt. */
function ExcelContent({ entry, src }: { entry: DriveEntry; src: string }) {
  const [sheets] = useLoad(() => loadSheets(src), src)
  if (sheets.status === 'error') return <Placeholder entry={entry} />
  if (sheets.status !== 'ready') return <div className={styles.placeholder} aria-busy="true" />
  return <SheetView sheets={sheets.data} label={entry.name} />
}

/** Text geht durch React, Bilder nur als data:-URL mit Bildtyp; nichts aus der Datei wird als HTML ausgeführt. */
function PowerPointContent({ entry, src }: { entry: DriveEntry; src: string }) {
  const [deck] = useLoad(() => loadDeck(src), src)
  if (deck.status === 'error') return <Placeholder entry={entry} />
  if (deck.status !== 'ready') return <div className={styles.placeholder} aria-busy="true" />
  return <SlideView deck={deck.data} label={entry.name} />
}
