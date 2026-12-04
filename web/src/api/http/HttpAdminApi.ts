import type { AdminApi } from '../AdminApi'
import type { AdminAction, AdminLibrary, AdminUser, LibraryPermission, AdminErrors, AdminStatus, ErrorWindow, Invite, NewInvite, Session, UsageItem } from '../adminTypes'
import type { components } from '../schema.gen'
import { ACTIVITY_PAGE_SIZE, ApiError } from '../types'
import { toActivity } from './HttpDriveApi'
import { apiUrl, requestJson } from './request'

type Wire = components['schemas']
interface WireHealth {
  status: 'ok' | 'maintenance'
  uptime_secs: number
}

const RESTART_POLL_MS = 1000
const RESTART_TIMEOUT_MS = 90_000

/** Admin-Endpunkte aus `docs/api/openapi.yaml`, übersetzt ins Modell der Admin-Seite. */
export class HttpAdminApi implements AdminApi {
  private readonly sleep: (ms: number) => Promise<void>

  constructor(sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms))) {
    this.sleep = sleep
  }

  async status() {
    return toStatus(await requestJson<Wire['AdminStatus']>('GET', apiUrl('/admin/status')))
  }

  async errors(window: ErrorWindow): Promise<AdminErrors> {
    return requestJson<Wire['AdminErrors']>('GET', apiUrl('/admin/errors', { window }))
  }

  async usage() {
    return requestJson<UsageItem[]>('GET', apiUrl('/admin/usage'))
  }

  async invites() {
    return (await requestJson<Wire['Invite'][]>('GET', apiUrl('/admin/invites'))).map(toInvite)
  }

  async createInvite({ name, quotaBytes, validHours }: NewInvite) {
    const body = { name, quota_bytes: quotaBytes, valid_hours: validHours }
    const created = await requestJson<Wire['Invite'] & { url: string }>('POST', apiUrl('/admin/invites'), body)
    return { ...toInvite(created), url: created.url }
  }

  async revokeInvite(id: string) {
    await requestJson('DELETE', apiUrl(`/admin/invites/${encodeURIComponent(id)}`))
  }

  async users() {
    return requestJson<AdminUser[]>('GET', apiUrl('/admin/users'))
  }

  async libraries() {
    return requestJson<AdminLibrary[]>('GET', apiUrl('/admin/libraries'))
  }

  async createLibrary(name: string, from?: string) {
    return requestJson<AdminLibrary>('POST', apiUrl('/admin/libraries'), { name, from })
  }

  async setMember(libraryId: string, user: string, permission: LibraryPermission) {
    await requestJson('PUT', memberUrl(libraryId, user), { permission })
  }

  async removeMember(libraryId: string, user: string) {
    await requestJson('DELETE', memberUrl(libraryId, user))
  }

  async sessions() {
    return (await requestJson<Wire['Session'][]>('GET', apiUrl('/sessions'))).map(toSession)
  }

  async endSession(id: string) {
    await requestJson('DELETE', apiUrl(`/sessions/${encodeURIComponent(id)}`))
  }

  async activity(before?: number) {
    return (await requestJson<Wire['Activity'][]>('GET', apiUrl('/admin/activity', { before, limit: ACTIVITY_PAGE_SIZE }))).map(toActivity)
  }

  async runAction(action: AdminAction) {
    const sentAt = Date.now()
    await requestJson('POST', apiUrl(`/admin/actions/${action}`))
    if (action === 'restart_service') await this.waitForRestart(sentAt)
  }

  /**
   * Der Server antwortet vor dem Neustart. Fertig ist er erst, wenn /health wieder antwortet
   * und die Laufzeit zeigt, dass es der neue Prozess ist.
   */
  private async waitForRestart(sentAt: number) {
    while (Date.now() - sentAt < RESTART_TIMEOUT_MS) {
      await this.sleep(RESTART_POLL_MS)
      const health = await requestJson<WireHealth>('GET', apiUrl('/health')).catch(() => null)
      if (health && health.uptime_secs * 1000 <= Date.now() - sentAt) return
    }
    throw new ApiError('internal', 'Server nach dem Neustart nicht erreichbar')
  }
}

function memberUrl(libraryId: string, user: string) {
  return apiUrl(`/admin/libraries/${encodeURIComponent(libraryId)}/members/${encodeURIComponent(user)}`)
}

/** Neue Felder fehlen bei älteren Servern; dann gelten sie als unbekannt. */
export function toStatus(wire: Wire['AdminStatus']): AdminStatus {
  const backup = wire.backup
  return {
    uptimeSecs: wire.uptime_secs,
    availability7d: wire.availability_7d ?? null,
    availabilityDaily: (wire.availability_daily ?? []).map(({ day, ratio }) => ({ day, ratio })),
    maintenance: wire.maintenance,
    backup: {
      result: backup?.result ?? 'never',
      lastRunAt: backup?.last_run_at ?? null,
      lastOkAt: backup?.last_ok_at ?? null,
      durationSecs: backup?.duration_secs ?? null,
      target: backup?.target ?? null,
      message: backup?.message ?? null,
    },
    disk: {
      totalBytes: wire.disk.total_bytes,
      usedBytes: wire.disk.used_bytes,
      smartOk: wire.disk.smart_ok ?? null,
      temperatureC: wire.disk.temperature_c ?? null,
      powerOnHours: wire.disk.power_on_hours ?? null,
      reallocatedSectors: wire.disk.reallocated_sectors ?? null,
      pendingSectors: wire.disk.pending_sectors ?? null,
      lastTest: wire.disk.last_test ?? null,
    },
    system: {
      cpuPercent: wire.system.cpu_percent,
      ramUsedBytes: wire.system.ram_used_bytes,
      ramTotalBytes: wire.system.ram_total_bytes,
      temperatureC: wire.system.temperature_c ?? null,
      undervoltage: wire.system.undervoltage ?? false,
    },
  }
}

function toInvite(wire: Wire['Invite']): Invite {
  return {
    id: wire.id,
    name: wire.name ?? null,
    quotaBytes: wire.quota_bytes ?? null,
    isAdmin: wire.is_admin,
    existingAccount: wire.existing_account ?? false,
    createdAt: wire.created_at,
    expiresAt: wire.expires_at,
  }
}

function toSession(wire: Wire['Session']): Session {
  return {
    id: wire.id,
    user: wire.user,
    kind: wire.kind,
    device: wire.device ?? null,
    createdAt: wire.created_at,
    lastSeenAt: wire.last_seen_at,
    current: wire.current,
  }
}
