/** Modell der Admin-Seite, abgeleitet aus /admin/* und /sessions in `docs/api/openapi.yaml`. */
import type { components, paths } from './schema.gen'

type Wire = components['schemas']

export type ErrorWindow = Wire['AdminErrors']['window']
export type ErrorArea = Wire['AdminErrors']['areas'][number]['area']
export type SessionKind = Wire['Session']['kind']
export type AdminAction = paths['/admin/actions/{action}']['post']['parameters']['path']['action']
export type UsageItem = paths['/admin/usage']['get']['responses'][200]['content']['application/json'][number]
export type BackupResult = NonNullable<Wire['AdminStatus']['backup']>['result']

export interface DiskStatus {
  totalBytes: number
  usedBytes: number
  smartOk: boolean
  temperatureC: number | null
  powerOnHours: number | null
  reallocatedSectors: number | null
  pendingSectors: number | null
  lastTest: string | null
}

export interface SystemStatus {
  cpuPercent: number
  ramUsedBytes: number
  ramTotalBytes: number
  temperatureC: number | null
  undervoltage: boolean
}

export interface BackupStatus {
  result: BackupResult
  lastRunAt: number | null
  durationSecs: number | null
  /** Lesbar, z. B. „Offsite (restic)“ */
  target: string | null
  /** Bei `failed` die Ursache */
  message: string | null
}

export interface DayAvailability {
  /** `JJJJ-MM-TT` */
  day: string
  /** Anteil 0..1, `null`: keine Messung */
  ratio: number | null
}

export interface AdminStatus {
  uptimeSecs: number
  /** Anteil 0..1 */
  availability7d: number | null
  /** Letzte 30 Tage, ältester zuerst */
  availabilityDaily: DayAvailability[]
  maintenance: boolean
  backup: BackupStatus
  disk: DiskStatus
  system: SystemStatus
}

export interface AreaErrors {
  area: ErrorArea
  requests: number
  errors: number
}

export interface RecentError {
  at: number
  area: string
  code: string
  message: string
}

export interface AdminErrors {
  window: ErrorWindow
  areas: AreaErrors[]
  recent: RecentError[]
}

export interface Invite {
  id: string
  /** Vorschlag für den Nutzernamen */
  name: string | null
  /** `null`: ohne Kontingent */
  quotaBytes: number | null
  /** Lädt zu einem Admin-Konto ein; ohne Namen meist die automatische vom ersten Start. */
  isAdmin: boolean
  /** Passkey für das bestehende Konto `name`. */
  existingAccount: boolean
  createdAt: number
  expiresAt: number
}

export interface NewInvite {
  name: string | null
  /** Bestehendes Konto: der Link fügt ihm einen Passkey hinzu, `name` und Kontingent zählen dann nicht. */
  user: string | null
  quotaBytes: number | null
  /** 1 bis 720 */
  validHours: number
}

export type LibraryPermission = Wire['Scope']
export type AdminLibrary = Wire['AdminLibrary']
export type LibraryMember = AdminLibrary['members'][number]
export type AdminUser = paths['/admin/users']['get']['responses'][200]['content']['application/json'][number]

export interface Session {
  id: string
  user: string
  kind: SessionKind
  device: string | null
  createdAt: number
  lastSeenAt: number
  /** Die Sitzung dieses Browsers. */
  current: boolean
}
