import type { AdminApi } from '../AdminApi'
import type { AdminAction, AdminStatus, ErrorWindow, Session } from '../adminTypes'
import { ApiError } from '../types'
import { STATUS_FIXTURE, USAGE_FIXTURE, errorsFixture, sessionsFixture } from './adminFixtures'

/** Admin-Daten im Speicher. Aktionen verändern den Zustand so, wie der Server es tun würde. */
export class MockAdminApi implements AdminApi {
  private state: AdminStatus = structuredClone(STATUS_FIXTURE)
  private sessionList: Session[]
  private readonly now: () => number

  constructor(now: () => number = () => Math.floor(Date.now() / 1000)) {
    this.now = now
    this.sessionList = sessionsFixture(now())
  }

  async status() {
    return structuredClone(this.state)
  }

  async errors(window: ErrorWindow) {
    return errorsFixture(window, this.now())
  }

  async usage() {
    return structuredClone(USAGE_FIXTURE)
  }

  async sessions() {
    return [...this.sessionList]
  }

  async endSession(id: string) {
    if (!this.sessionList.some((s) => s.id === id)) throw new ApiError('not_found', 'Sitzung fehlt')
    this.sessionList = this.sessionList.filter((s) => s.id !== id)
  }

  async runAction(action: AdminAction) {
    if (action === 'maintenance_on' || action === 'maintenance_off') this.state.maintenance = action === 'maintenance_on'
    if (action === 'smart_short_test') this.state.disk.lastTest = 'Kurztest läuft'
    if (action === 'backup_start') this.state.backup.result = 'running'
    if (action === 'restart_service') this.state.uptimeSecs = 0
  }
}
