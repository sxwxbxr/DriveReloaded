import type { DriveEntry } from '../../api/types'
import { fileKind, type FileKind } from '../../shared/lib/fileKind'
import { Icon, type IconName } from '../../shared/ui/Icon'
import styles from './EntryIcon.module.css'

const ICONS: Record<FileKind, IconName> = {
  folder: 'folder', image: 'image', pdf: 'pdf', video: 'video', audio: 'audio', document: 'document', other: 'file',
}

export function EntryIcon({ entry, size = 22 }: { entry: DriveEntry; size?: number }) {
  const kind = fileKind(entry)
  return <Icon name={ICONS[kind]} size={size} strokeWidth={size > 32 ? 1.5 : 1.8} className={styles[kind]} />
}
