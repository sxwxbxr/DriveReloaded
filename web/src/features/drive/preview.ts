/** Mehr Text zeigt die Vorschau nicht, der Rest steht im Download. */
export const TEXT_PREVIEW_BYTES = 256 * 1024

type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'text' | 'none'

export function previewKind(mime: string | undefined): Kind {
  if (!mime) return 'none'
  if (mime.startsWith('image/')) return 'image'
  if (mime.startsWith('video/')) return 'video'
  if (mime.startsWith('audio/')) return 'audio'
  if (mime === 'application/pdf') return 'pdf'
  if (mime.startsWith('text/') || mime === 'application/json') return 'text'
  return 'none'
}

export async function loadText(src: string): Promise<string> {
  // Server ohne Range-Unterstützung schicken alles, deshalb zusätzlich abschneiden.
  const response = await fetch(src, { headers: { Range: `bytes=0-${TEXT_PREVIEW_BYTES - 1}` } })
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const bytes = new Uint8Array(await response.arrayBuffer()).subarray(0, TEXT_PREVIEW_BYTES)
  return new TextDecoder().decode(bytes)
}
