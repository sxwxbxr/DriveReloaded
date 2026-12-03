/** Modell der Admin-Seite, abgeleitet aus /admin/* und /sessions in `docs/api/openapi.yaml`. */
import type { components } from './schema.gen'

type Wire = components['schemas']

export type ErrorWindow = Wire['AdminErrors']['window']
export type ErrorArea = Wire['AdminErrors']['areas'][number]['area']
export type SessionKind = Wire['Session']['kind']
export type AdminAction = 'maintenance_on' | 'maintenance_off' | 'smart_short_test' | 'empty_trash_older'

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

export interface AdminStatus {
  uptimeSecs: number
  /** Anteil 0..1 */
  availability7d: number | null
  maintenance: boolean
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

export interface Session {
  id: string
  user: string
  kind: SessionKind
  device: string | null
  createdAt: number
  lastSeenAt: number
}
