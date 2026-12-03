import type { DriveEntry } from '../../api/types'

export type FileKind = 'folder' | 'image' | 'pdf' | 'video' | 'audio' | 'document' | 'other'

const BY_EXTENSION: Record<string, FileKind> = {
  jpg: 'image', jpeg: 'image', png: 'image', gif: 'image', webp: 'image', heic: 'image', svg: 'image',
  pdf: 'pdf',
  mp4: 'video', mov: 'video', mkv: 'video', webm: 'video',
  mp3: 'audio', m4a: 'audio', flac: 'audio', wav: 'audio',
  txt: 'document', md: 'document', doc: 'document', docx: 'document', xls: 'document', xlsx: 'document',
  ppt: 'document', pptx: 'document', odt: 'document', ods: 'document', csv: 'document',
}

/** Bestimmt das Symbol eines Eintrags: zuerst über den MIME-Typ, sonst über die Endung. */
export function fileKind(entry: Pick<DriveEntry, 'isDir' | 'name' | 'mime'>): FileKind {
  if (entry.isDir) return 'folder'
  const mime = entry.mime ?? ''
  if (mime === 'application/pdf') return 'pdf'
  const family = mime.split('/')[0]
  if (family === 'image' || family === 'video' || family === 'audio') return family
  const ext = entry.name.includes('.') ? entry.name.split('.').pop()!.toLowerCase() : ''
  return BY_EXTENSION[ext] ?? (family === 'text' ? 'document' : 'other')
}
