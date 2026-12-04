/** Mehr Text zeigt die Vorschau nicht, der Rest steht im Download. */
export const TEXT_PREVIEW_BYTES = 256 * 1024

type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'text' | 'word' | 'none'

const WORD = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document'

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
  const response = await fetch(src)
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const [{ renderAsync }, blob] = await Promise.all([import('docx-preview'), response.blob()])
  const body = document.createElement('div')
  const styles = document.createElement('div')
  await renderAsync(blob, body, styles, { useBase64URL: true, ignoreLastRenderedPageBreak: true })
  return `<!doctype html><meta charset="utf-8">${styles.innerHTML}${body.innerHTML}`
}
