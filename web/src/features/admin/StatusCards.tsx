import type { AdminStatus, BackupResult, DayAvailability } from '../../api/adminTypes'
import { formatBytes, formatCount, formatDuration, formatModified, formatPercent, formatRate, formatTime } from '../../shared/lib/format'
import { Badge, Card, Facts } from '../../shared/ui/Card'
import { Icon } from '../../shared/ui/Icon'
import styles from './AdminPage.module.css'

const orDash = (value: number | null, unit = '') => (value === null ? '–' : `${formatCount(value)}${unit}`)

export function DiskCard({ disk }: { disk: AdminStatus['disk'] }) {
  return (
    <Card
      title="Plattenzustand"
      aside={
        disk.smartOk === null ? (
          <span>Nicht eingerichtet</span>
        ) : disk.smartOk ? (
          <Badge tone="ok">
            <Icon name="check" size={14} strokeWidth={2.4} />
            Gut
          </Badge>
        ) : (
          <Badge tone="warn">Prüfen</Badge>
        )
      }
    >
      <Facts
        items={[
          ['Temperatur', orDash(disk.temperatureC, ' °C')],
          ['Defekte Sektoren', orDash(disk.reallocatedSectors)],
          ['Wartende Sektoren', orDash(disk.pendingSectors)],
          ['Betriebsstunden', orDash(disk.powerOnHours, ' h')],
          ['Selbsttest', disk.lastTest ?? '–'],
        ]}
      />
    </Card>
  )
}

export function SpaceCard({ disk }: { disk: AdminStatus['disk'] }) {
  return (
    <Card title="Plattenauslastung">
      <div className={styles.bigNumber}>
        <strong>{formatPercent(disk.usedBytes, disk.totalBytes)}</strong>
        <span>
          {formatBytes(disk.usedBytes)} von {formatBytes(disk.totalBytes)}
        </span>
      </div>
      <meter className={styles.meter} min={0} max={disk.totalBytes} value={disk.usedBytes} aria-label="Belegt" />
    </Card>
  )
}

export function UptimeCard({ status }: { status: AdminStatus }) {
  const availability = status.availability7d === null ? '–' : formatRate(status.availability7d, 1)
  return (
    <Card title="Laufzeit">
      <Facts
        items={[
          ['Dienst', formatDuration(status.uptimeSecs)],
          ['Erreichbar, 7 Tage', availability],
        ]}
      />
      {status.availabilityDaily.length > 0 && <AvailabilityStrip days={status.availabilityDaily} />}
    </Card>
  )
}

/** Ein Balken je Tag; Tage unter 99 % fallen auf, Tage ohne Messung bleiben grau. */
function AvailabilityStrip({ days }: { days: DayAvailability[] }) {
  return (
    <ol className={styles.days} aria-label="Erreichbarkeit je Tag">
      {days.map(({ day, ratio }) => {
        const label = `${day}: ${ratio === null ? 'keine Messung' : formatRate(ratio, 1)}`
        const tone = ratio === null ? styles.dayNone : ratio < 0.99 ? styles.dayLow : styles.dayOk
        return <li key={day} className={`${styles.day} ${tone}`} title={label} aria-label={label} />
      })}
    </ol>
  )
}

// null: neutral ohne Farbe
const BACKUP_BADGE: Record<BackupResult, { tone: 'ok' | 'warn' | null; label: string }> = {
  ok: { tone: 'ok', label: 'Gut' },
  running: { tone: 'ok', label: 'Läuft' },
  skipped: { tone: null, label: 'Ziel nicht erreichbar' },
  failed: { tone: 'warn', label: 'Fehlgeschlagen' },
  never: { tone: 'warn', label: 'Noch nie' },
  not_configured: { tone: null, label: 'Nicht eingerichtet' },
}

const when = (at: number | null) => (at === null ? '–' : `${formatModified(at)} ${formatTime(at)}`)

export function BackupCard({ backup }: { backup: AdminStatus['backup'] }) {
  const badge = BACKUP_BADGE[backup.result]
  if (backup.result === 'not_configured') {
    return (
      <Card title="Backup" aside={<span>{badge.label}</span>}>
        <p>Einrichten lässt sich die Sicherung beim erneuten Ausführen des Installers.</p>
      </Card>
    )
  }
  return (
    <Card title="Backup" aside={badge.tone ? <Badge tone={badge.tone}>{badge.label}</Badge> : <span>{badge.label}</span>}>
      <Facts
        items={[
          ['Letzter Lauf', when(backup.lastRunAt)],
          ['Zuletzt gesichert', when(backup.lastOkAt)],
          ['Dauer', backup.durationSecs === null ? '–' : formatDuration(backup.durationSecs)],
          ['Ziel', backup.target ?? '–'],
          ...(backup.result === 'failed' || backup.result === 'skipped' ? [['Ursache', backup.message ?? '–'] as [string, string]] : []),
        ]}
      />
    </Card>
  )
}

export function SystemCard({ system }: { system: AdminStatus['system'] }) {
  return (
    <Card title="System">
      <Facts
        items={[
          ['CPU', `${Math.round(system.cpuPercent)} %`],
          ['Arbeitsspeicher', `${formatBytes(system.ramUsedBytes)} von ${formatBytes(system.ramTotalBytes)}`],
          ['Temperatur', system.temperatureC === null ? '–' : `${Math.round(system.temperatureC)} °C`],
          ['Unterspannung', system.undervoltage ? 'erkannt' : 'keine'],
        ]}
      />
    </Card>
  )
}
