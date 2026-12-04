import type { Account, Activity, DriveEntry } from '../types'

const DAY = 24 * 60 * 60
const KB = 1024
const MB = 1024 * KB
const GB = 1024 * MB
const TB = 1024 * GB

type Seed = Omit<DriveEntry, 'id' | 'modified' | 'rev'> & { daysAgo: number }

/** Name ohne Präfix des Bereichs: `@Documents` heisst „Documents“. */
const nameOf = (path: string) => (path.split('/').pop() ?? path).replace(/^@/, '')

function folder(path: string, daysAgo: number): Seed {
  return { name: nameOf(path), path, isDir: true, size: 0, daysAgo }
}

function file(path: string, size: number, mime: string, daysAgo: number): Seed {
  return { name: nameOf(path), path, isDir: false, size, mime, daysAgo }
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

/** Bibliotheken liegen wie im Vertrag unter `@<Name>` im selben Pfadraum. */
const LIBRARY_SEEDS: Seed[] = [
  folder('@Documents', 38),
  folder('@Downloads', 313),
  file('@Documents/Steuererklärung 2025.pdf', 1.8 * MB, 'application/pdf', 38),
  file('@Downloads/Handbuch Pi 5.pdf', 6.2 * MB, 'application/pdf', 313),
]

/** Mit mir Geteiltes, wie es `GET /shared` unter `~<Besitzer>/<Name>` liefert. */
const SHARED_SEEDS: Seed[] = [
  folder('~Mia/Rezepte', 3),
  file('~Mia/Rezepte/Zopf.txt', 2 * KB, 'text/plain', 3),
  file('~Jonas/Ferien Tessin.jpg', 3.4 * MB, 'image/jpeg', 8),
]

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
  return materialize(LIBRARY_SEEDS, 'l', now)
}

export function sharedFixture(now: number): DriveEntry[] {
  return materialize(SHARED_SEEDS, 's', now)
}

export const ACCOUNT_FIXTURE: Account = { name: 'Seya', displayName: null, isAdmin: true, usedBytes: Math.round(3.1 * TB), quotaBytes: Math.round(9.1 * TB), maxUploadBytes: 50 * GB }

export function activityFixture(now: number): Activity[] {
  return [
    { id: 3, at: now - 600, user: 'Seya', via: 'session', action: 'upload', path: 'Notizen.txt', to: null },
    { id: 2, at: now - 7200, user: 'Seya', via: 'mcp', action: 'move', path: 'Scan.pdf', to: 'Belege/Scan.pdf' },
    { id: 1, at: now - 90000, user: 'Seya', via: 'device', action: 'share', path: 'Fotos', to: 'Mia' },
  ]
}
