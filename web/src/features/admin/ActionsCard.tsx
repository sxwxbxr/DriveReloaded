import { useState } from 'react'
import type { AdminAction } from '../../api/adminTypes'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import styles from './AdminPage.module.css'

interface ActionsCardProps {
  maintenance: boolean
  onRun: (action: AdminAction) => void
}

export function ActionsCard({ maintenance, onRun }: ActionsCardProps) {
  const [confirmEmpty, setConfirmEmpty] = useState(false)

  return (
    <Card title="Aktionen">
      <div className={styles.actions}>
        <button
          type="button"
          role="switch"
          aria-checked={maintenance}
          className={styles.switchRow}
          onClick={() => onRun(maintenance ? 'maintenance_off' : 'maintenance_on')}
        >
          Wartungsmodus
          <span className={styles.switch} aria-hidden="true" />
        </button>
        <Button onClick={() => onRun('smart_short_test')}>SMART-Kurztest starten</Button>
        <Button variant="danger" onClick={() => setConfirmEmpty(true)}>
          Papierkorb leeren
        </Button>
      </div>
      {confirmEmpty && (
        <Dialog title="Alte Papierkorb-Einträge endgültig löschen?" onClose={() => setConfirmEmpty(false)}>
          <DialogActions>
            <Button onClick={() => setConfirmEmpty(false)}>Abbrechen</Button>
            <Button
              variant="primary"
              className={styles.dangerConfirm}
              onClick={() => {
                setConfirmEmpty(false)
                onRun('empty_trash_older')
              }}
            >
              Löschen
            </Button>
          </DialogActions>
        </Dialog>
      )}
    </Card>
  )
}
