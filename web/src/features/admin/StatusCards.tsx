import type { AdminStatus } from '../../api/adminTypes'
import { formatBytes, formatCount, formatDuration, formatPercent } from '../../shared/lib/format'
import { Badge, Card, Facts } from '../../shared/ui/Card'
import { Icon } from '../../shared/ui/Icon'
import styles from './AdminPage.module.css'

const orDash = (value: number | null, unit = '') => (value === null ? '–' : `${formatCount(value)}${unit}`)

export function DiskCard({ disk }: { disk: AdminStatus['disk'] }) {
  return (
    <Card
      title="Plattenzustand"
      aside={
        disk.smartOk ? (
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
  const availability = status.availability7d === null ? '–' : `${(status.availability7d * 100).toFixed(1).replace('.', ',')} %`
  return (
    <Card title="Laufzeit">
      <Facts
        items={[
          ['Dienst', formatDuration(status.uptimeSecs)],
          ['Erreichbar, 7 Tage', availability],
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
