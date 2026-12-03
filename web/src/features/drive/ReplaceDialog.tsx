import { useState } from 'react'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import styles from './ReplaceDialog.module.css'
import type { ReplaceAnswer, ReplaceChoice } from './useUploads'

/** Fragt beim Upload, was mit einer gleichnamigen Datei geschehen soll. Esc lässt die Datei aus. */
export function ReplaceDialog({ name, onChoose }: { name: string; onChoose: (answer: ReplaceAnswer) => void }) {
  const [forAll, setForAll] = useState(false)
  const choose = (choice: ReplaceChoice) => onChoose({ choice, forAll })
  return (
    <Dialog title={`„${name}“ ist schon vorhanden`} onClose={() => onChoose({ choice: 'skip', forAll: false })}>
      <label className={styles.check}>
        <input type="checkbox" checked={forAll} onChange={(e) => setForAll(e.target.checked)} />
        Für alle weiteren Dateien übernehmen
      </label>
      <DialogActions>
        <Button onClick={() => choose('skip')}>Auslassen</Button>
        <Button onClick={() => choose('keep')}>Beide behalten</Button>
        <Button variant="primary" onClick={() => choose('replace')}>
          Ersetzen
        </Button>
      </DialogActions>
    </Dialog>
  )
}
