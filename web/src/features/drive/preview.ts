import type { Deck } from './pptx'

/** Mehr Text zeigt die Vorschau nicht, der Rest steht im Download. */
export const TEXT_PREVIEW_BYTES = 256 * 1024

type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'text' | 'word' | 'excel' | 'powerpoint' | 'none'

const WORD = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document'
const EXCEL = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
const POWERPOINT = 'application/vnd.openxmlformats-officedocument.presentationml.presentation'

/** Grössere Office-Dateien würden den Tab lange blockieren; dafür gibt es den Download. */
export const OFFICE_PREVIEW_BYTES = 30 * 1024 * 1024

export function previewKind(mime: string | undefined): Kind {
  if (!mime) return 'none'
  if (mime.startsWith('image/')) return 'image'
  if (mime.startsWith('video/')) return 'video'
  if (mime.startsWith('audio/')) return 'audio'
  if (mime === 'application/pdf') return 'pdf'
  if (mime.startsWith('text/') || mime === 'application/json') return 'text'
  if (mime === WORD) return 'word'
  if (mime === EXCEL) return 'excel'
  if (mime === POWERPOINT) return 'powerpoint'
  return 'none'
}

export async function loadText(src: string): Promise<string> {
  // Server ohne Range-Unterstützung schicken alles, deshalb zusätzlich abschneiden.
  const response = await fetch(src, { headers: { Range: `bytes=0-${TEXT_PREVIEW_BYTES - 1}` } })
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const bytes = new Uint8Array(await response.arrayBuffer()).subarray(0, TEXT_PREVIEW_BYTES)
  return new TextDecoder().decode(bytes)
}

/**
 * Setzt ein .docx in eigenständiges HTML um, für ein `<iframe sandbox>`: Inhalt aus fremden Dateien
 * läuft so ohne Skripte und ohne Zugriff auf die Anmeldung. Bilder kommen als data:-URLs mit.
 */
export async function renderWord(src: string): Promise<string> {
  const [{ renderAsync }, blob] = await Promise.all([import('docx-preview'), loadBlob(src)])
  const body = document.createElement('div')
  const styles = document.createElement('div')
  await renderAsync(blob, body, styles, { useBase64URL: true, ignoreLastRenderedPageBreak: true })
  // Die CSP verbietet jedes Nachladen von aussen, etwa Tracking-Bilder aus einer präparierten Datei.
  return `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; font-src data:; style-src 'unsafe-inline'">${styles.innerHTML}${body.innerHTML}`
}

export type SheetCell = string | number | boolean | Date | null
export interface Sheet {
  name: string
  rows: SheetCell[][]
}

/** Liest alle Blätter eines .xlsx; nur Werte, ohne Formatierung und Formeln. */
export async function loadSheets(src: string): Promise<Sheet[]> {
  const [{ default: readXlsxFile }, blob] = await Promise.all([import('read-excel-file/browser'), loadBlob(src)])
  return (await readXlsxFile(blob)).map(({ sheet, data }) => ({ name: sheet, rows: data }))
}

/** Folien als Text und Bilder; der Leser kommt erst beim Öffnen mit. */
export async function loadDeck(src: string): Promise<Deck> {
  const [{ readDeck }, blob] = await Promise.all([import('./pptx'), loadBlob(src)])
  return readDeck(blob)
}

async function loadBlob(src: string): Promise<Blob> {
  const response = await fetch(src)
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  return response.blob()
}
