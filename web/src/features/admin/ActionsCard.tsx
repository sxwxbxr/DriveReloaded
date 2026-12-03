import { useState } from 'react'
import type { AdminAction } from '../../api/adminTypes'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import styles from './AdminPage.module.css'

/** Aktionen, die alle Nutzer treffen oder Daten löschen, brauchen eine Rückfrage. */
const CONFIRM: Partial<Record<AdminAction, { title: string; label: string }>> = {
  maintenance_on: { title: 'Wartungsmodus einschalten?', label: 'Einschalten' },
  empty_trash_older: { title: 'Alte Papierkorb-Einträge endgültig löschen?', label: 'Löschen' },
  restart_service: { title: 'DriveReloaded neu starten?', label: 'Neu starten' },
}

interface ActionsCardProps {
  maintenance: boolean
  onRun: (action: AdminAction) => void
}

export function ActionsCard({ maintenance, onRun }: ActionsCardProps) {
  const [confirming, setConfirming] = useState<AdminAction | null>(null)

  return (
    <Card title="Aktionen">
      <div className={styles.actions}>
        <button
          type="button"
          role="switch"
          aria-checked={maintenance}
          className={styles.switchRow}
          onClick={() => (maintenance ? onRun('maintenance_off') : setConfirming('maintenance_on'))}
        >
          Wartungsmodus
          <span className={styles.switch} aria-hidden="true" />
        </button>
        <Button onClick={() => onRun('smart_short_test')}>SMART-Kurztest starten</Button>
        <Button onClick={() => onRun('backup_start')}>Backup starten</Button>
        <Button onClick={() => setConfirming('restart_service')}>Dienst neu starten</Button>
        <Button variant="danger" onClick={() => setConfirming('empty_trash_older')}>
          Papierkorb leeren
        </Button>
      </div>
      {confirming && (
        <Dialog title={CONFIRM[confirming]?.title ?? ''} onClose={() => setConfirming(null)}>
          <DialogActions>
            <Button onClick={() => setConfirming(null)}>Abbrechen</Button>
            <Button
              variant="primary"
              className={confirming === 'empty_trash_older' ? styles.dangerConfirm : undefined}
              onClick={() => {
                setConfirming(null)
                onRun(confirming)
              }}
            >
              {CONFIRM[confirming]?.label}
            </Button>
          </DialogActions>
        </Dialog>
      )}
    </Card>
  )
}
