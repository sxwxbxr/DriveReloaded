/**
 * Liest abgelegte Dateien und Ordner rekursiv. Jede Datei bekommt ihren Pfad relativ zur
 * Ablagestelle als `webkitRelativePath`, so wie beim Ordner-Upload über die Dateiauswahl.
 * `items` muss noch während des drop-Ereignisses übergeben werden, danach ist es leer.
 */
export function droppedFiles(transfer: DataTransfer): Promise<File[]> {
  const entries = [...transfer.items]
    .filter((item) => item.kind === 'file')
    .map((item) => item.webkitGetAsEntry())
    .filter((entry) => entry !== null)
  return collectAll(entries)
}

async function collectAll(entries: FileSystemEntry[]): Promise<File[]> {
  const files: File[] = []
  for (const entry of entries) files.push(...(await collect(entry)))
  return files
}

async function collect(entry: FileSystemEntry): Promise<File[]> {
  if (isFile(entry)) {
    const file = await new Promise<File>((resolve, reject) => entry.file(resolve, reject))
    // Der Browser lässt das Feld bei abgelegten Dateien leer; useUploads liest daraus den Zielordner.
    Object.defineProperty(file, 'webkitRelativePath', { value: entry.fullPath.replace(/^\//, '') })
    return [file]
  }
  if (isDirectory(entry)) return collectAll(await readAll(entry))
  return []
}

/** `readEntries` liefert nur einen Teil je Aufruf, deshalb bis zur leeren Antwort lesen. */
async function readAll(directory: FileSystemDirectoryEntry): Promise<FileSystemEntry[]> {
  const reader = directory.createReader()
  const all: FileSystemEntry[] = []
  for (;;) {
    const batch = await new Promise<FileSystemEntry[]>((resolve, reject) => reader.readEntries(resolve, reject))
    if (batch.length === 0) return all
    all.push(...batch)
  }
}

const isFile = (entry: FileSystemEntry): entry is FileSystemFileEntry => entry.isFile
const isDirectory = (entry: FileSystemEntry): entry is FileSystemDirectoryEntry => entry.isDirectory
