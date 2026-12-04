import type { AdminLibrary, AdminUser, AdminErrors, AdminStatus, ErrorWindow, Session, UsageItem } from '../adminTypes'

const GB = 1024 ** 3
const TB = 1024 ** 4

/** Werte aus dem Pi-Inventar vom 3.12.2026 (docs/inventar-pi.md). */
export const STATUS_FIXTURE: AdminStatus = {
  uptimeSecs: 6 * 86_400 + 4 * 3600,
  availability7d: 0.999,
  availabilityDaily: Array.from({ length: 30 }, (_, i) => ({
    day: new Date(Date.UTC(2026, 10, 4 + i)).toISOString().slice(0, 10),
    ratio: i === 21 ? 0.97 : i < 3 ? null : 1,
  })),
  maintenance: false,
  backup: { result: 'ok', lastRunAt: 1_796_256_000, lastOkAt: 1_796_256_000, durationSecs: 2_460, target: 'Home-PC (D:)', message: null },
  disk: {
    totalBytes: Math.round(9.1 * TB),
    usedBytes: Math.round(5.4 * TB),
    smartOk: true,
    temperatureC: 34,
    powerOnHours: 7528,
    reallocatedSectors: 0,
    pendingSectors: 0,
    lastTest: 'Langtest läuft',
  },
  system: { cpuPercent: 12, ramUsedBytes: 2 * GB, ramTotalBytes: Math.round(7.9 * GB), temperatureC: 53, undervoltage: false },
}

export const USAGE_FIXTURE: UsageItem[] = [
  { kind: 'user', name: 'Seya', bytes: Math.round(3.9 * TB) },
  { kind: 'library', name: 'Documents', bytes: 553 * GB },
  { kind: 'other', name: 'Andere Daten', bytes: 370 * GB },
  { kind: 'library', name: 'Downloads', bytes: 313 * GB },
  { kind: 'versions', name: 'Versionen', bytes: 220 * GB },
  { kind: 'trash', name: 'Papierkorb', bytes: 48 * GB },
]

export function errorsFixture(window: ErrorWindow, now: number): AdminErrors {
  const scale = window === '24h' ? 1 : 7
  return {
    window,
    areas: [
      { area: 'web', requests: 1204 * scale, errors: 2 * scale },
      { area: 'webdav', requests: 318 * scale, errors: 3 * scale },
      { area: 'sync', requests: 2870 * scale, errors: 3 * scale },
      { area: 'mcp', requests: 96 * scale, errors: 1 },
      { area: 'upload', requests: 212 * scale, errors: 2 * scale },
      { area: 'download', requests: 640 * scale, errors: 0 },
    ],
    recent: [
      { at: now - 1_800, area: 'webdav', code: 'internal', message: 'Zeitüberschreitung beim Schreiben' },
      { at: now - 12_000, area: 'web', code: 'invalid_input', message: 'Vorschaubild: Format nicht unterstützt (.heic)' },
      { at: now - 22_000, area: 'web', code: 'unauthorized', message: 'Login: ungültiger Passkey' },
    ],
  }
}

export function sessionsFixture(now: number): Session[] {
  const session = (id: string, kind: Session['kind'], device: string, secondsAgo: number, user = 'Seya'): Session => ({
    id, user, kind, device, createdAt: now - 86_400, lastSeenAt: now - secondsAgo, current: id === 's1',
  })
  return [
    session('s1', 'web', 'Home-PC · Chrome', 0),
    session('s2', 'sync', 'MacBook Air', 120),
    session('s3', 'sync', 'Home-PC', 300),
    session('s4', 'mcp', 'Gemini CLI', 3600),
    session('s5', 'web', 'Mias iPad', 7200, 'Mia'),
  ]
}

export const USERS_FIXTURE: AdminUser[] = [
  { id: 'u1', name: 'Seya' },
  { id: 'u2', name: 'Mia' },
  { id: 'u3', name: 'Jonas' },
]

/** Wie `libraryFixture` in fixtures.ts. */
export const LIBRARIES_FIXTURE: AdminLibrary[] = [
  { id: 'l-documents', name: 'Documents', path: '@Documents', members: [{ user: 'Seya', permission: 'write' }] },
  { id: 'l-downloads', name: 'Downloads', path: '@Downloads', members: [{ user: 'Seya', permission: 'write' }, { user: 'Mia', permission: 'read' }] },
]
