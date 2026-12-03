import type { Account, DriveEntry } from '../types'

const DAY = 24 * 60 * 60
const KB = 1024
const MB = 1024 * KB
const GB = 1024 * MB
const TB = 1024 * GB

type Seed = Omit<DriveEntry, 'id' | 'modified' | 'rev'> & { daysAgo: number }

function folder(path: string, daysAgo: number): Seed {
  return { name: path.split('/').pop() ?? path, path, isDir: true, size: 0, daysAgo }
}

function file(path: string, size: number, mime: string, daysAgo: number): Seed {
  return { name: path.split('/').pop() ?? path, path, isDir: false, size, mime, daysAgo }
}

const DRIVE_SEEDS: Seed[] = [
  folder('Belege', 0),
  folder('Fotos', 5),
  folder('Projekte', 19),
  folder('Steuern 2026', 62),
  file('Offerte Küche.pdf', 1.2 * MB, 'application/pdf', 0),
  file('Mietvertrag.pdf', 840 * KB, 'application/pdf', 12),
  file('Budget 2027.xlsx', 64 * KB, 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', 14),
  file('Geburtstag.mp4', 412 * MB, 'video/mp4', 30),
  file('Notizen.txt', 4 * KB, 'text/plain', 34),
  file('Belege/Quittung Velo.pdf', 220 * KB, 'application/pdf', 0),
  file('Belege/Krankenkasse November.pdf', 310 * KB, 'application/pdf', 15),
  file('Belege/Stromrechnung Q3.pdf', 180 * KB, 'application/pdf', 55),
  file('Fotos/Wanderung Gotthard.jpg', 4.1 * MB, 'image/jpeg', 5),
  file('Fotos/Sonnenuntergang.jpg', 3.8 * MB, 'image/jpeg', 5),
  file('Fotos/Familie.jpg', 5.2 * MB, 'image/jpeg', 21),
  file('Fotos/Schnee.jpg', 2.9 * MB, 'image/jpeg', 31),
]

const LIBRARY_SEEDS: Seed[] = [folder('Documents', 38), folder('Downloads', 313)]

function materialize(seeds: Seed[], prefix: string, now: number): DriveEntry[] {
  return seeds.map(({ daysAgo, ...seed }, index) => ({
    ...seed,
    size: Math.round(seed.size),
    id: `${prefix}${index + 1}`,
    rev: 'r0',
    modified: now - daysAgo * DAY,
  }))
}

export function driveFixture(now: number): DriveEntry[] {
  return materialize(DRIVE_SEEDS, 'd', now)
}

export function libraryFixture(now: number): DriveEntry[] {
  const sizes = [554 * GB, 2.5 * TB]
  return materialize(LIBRARY_SEEDS, 'l', now).map((entry, i) => ({ ...entry, size: Math.round(sizes[i] ?? 0) }))
}

export const ACCOUNT_FIXTURE: Account = { name: 'Seya', isAdmin: true, usedBytes: Math.round(3.1 * TB), quotaBytes: Math.round(9.1 * TB) }
