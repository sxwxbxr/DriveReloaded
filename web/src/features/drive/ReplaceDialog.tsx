import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import type { ReplaceChoice } from './useUploads'

/** Fragt beim Upload, was mit einer gleichnamigen Datei geschehen soll. Esc lässt die Datei aus. */
export function ReplaceDialog({ name, onChoose }: { name: string; onChoose: (choice: ReplaceChoice) => void }) {
  return (
    <Dialog title={`„${name}“ ist schon vorhanden`} onClose={() => onChoose('skip')}>
      <DialogActions>
        <Button onClick={() => onChoose('skip')}>Auslassen</Button>
        <Button onClick={() => onChoose('keep')}>Beide behalten</Button>
        <Button variant="primary" onClick={() => onChoose('replace')}>
          Ersetzen
        </Button>
      </DialogActions>
    </Dialog>
  )
}
