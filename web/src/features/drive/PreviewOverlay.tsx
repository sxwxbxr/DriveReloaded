import { useEffect, useState } from 'react'
import type { DriveEntry } from '../../api/types'
import { useLoad } from '../../shared/lib/useLoad'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import styles from './PreviewOverlay.module.css'
import { loadSheets, loadText, OFFICE_PREVIEW_BYTES, previewKind, renderWord } from './preview'
import { SheetView } from './SheetView'

interface PreviewOverlayProps {
  entry: DriveEntry
  src: string
  onDownload: () => void
  onClose: () => void
}

/** Vollbild-Vorschau für Bilder, Video, Audio, PDF und Text; alles andere zeigt das Symbol. */
export function PreviewOverlay({ entry, src, onDownload, onClose }: PreviewOverlayProps) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === 'Escape' && onClose()
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  return (
    <div role="dialog" aria-modal="true" aria-label={entry.name} className={styles.overlay}>
      <div className={styles.bar}>
        <IconButton icon="close" label="Schliessen" size="l" className={styles.button} onClick={onClose} autoFocus />
        <span className={styles.name}>{entry.name}</span>
        <IconButton icon="download" label="Herunterladen" size="l" className={styles.download} onClick={onDownload} />
      </div>
      <div className={styles.stage}>
        <Content entry={entry} src={src} />
      </div>
    </div>
  )
}

function Content({ entry, src }: { entry: DriveEntry; src: string }) {
  const [failed, setFailed] = useState(false)
  const kind = failed ? 'none' : previewKind(entry.mime)
  if (kind === 'image') return <img className={styles.image} src={src} alt={entry.name} onError={() => setFailed(true)} />
  // Der Browser lädt per Range nur, was er abspielt; kann er das Format nicht, bleibt das Symbol.
  if (kind === 'video') return <video className={styles.image} src={src} controls autoPlay aria-label={entry.name} onError={() => setFailed(true)} />
  if (kind === 'audio') return <audio className={styles.audio} src={src} controls autoPlay aria-label={entry.name} onError={() => setFailed(true)} />
  if (kind === 'word' && entry.size <= OFFICE_PREVIEW_BYTES) return <WordContent entry={entry} src={src} />
  if (kind === 'excel' && entry.size <= OFFICE_PREVIEW_BYTES) return <ExcelContent entry={entry} src={src} />
  if (kind === 'pdf') return <iframe className={styles.frame} src={src} title={entry.name} />
  if (kind === 'text') return <TextContent entry={entry} src={src} />
  return <Placeholder entry={entry} />
}

function Placeholder({ entry }: { entry: DriveEntry }) {
  return (
    <div className={styles.placeholder}>
      <EntryIcon entry={entry} size={96} />
    </div>
  )
}

function TextContent({ entry, src }: { entry: DriveEntry; src: string }) {
  const [text] = useLoad(() => loadText(src), src)
  if (text.status === 'error') return <Placeholder entry={entry} />
  if (text.status !== 'ready') return null
  return (
    <pre className={styles.text} tabIndex={0} aria-label={entry.name}>
      {text.data}
    </pre>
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
