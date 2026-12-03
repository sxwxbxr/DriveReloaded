import { useState, type FormEvent } from 'react'
import { isValidName } from '../lib/paths'
import { Button } from './Button'
import { Dialog, DialogActions } from './Dialog'
import styles from './NameDialog.module.css'

interface NameDialogProps {
  title: string
  initialName: string
  submitLabel: string
  /** Fehlertext vom Server, z. B. wenn der Name schon vergeben ist. */
  error?: string
  onSubmit: (name: string) => void
  onClose: () => void
}

/** Fragt einen Datei- oder Ordnernamen ab. Markiert den Namen ohne Endung, wie Dateimanager es tun. */
export function NameDialog({ title, initialName, submitLabel, error, onSubmit, onClose }: NameDialogProps) {
  const [name, setName] = useState(initialName)
  const valid = isValidName(name)

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (valid) onSubmit(name.trim())
  }

  return (
    <Dialog title={title} onClose={onClose}>
      <form className={styles.form} onSubmit={submit}>
        <input
          aria-label="Name"
          className={styles.input}
          value={name}
          aria-invalid={error ? true : undefined}
          onChange={(event) => setName(event.target.value)}
          onFocus={(event) => selectStem(event.currentTarget)}
        />
        {error && (
          <p role="alert" className={styles.error}>
            {error}
          </p>
        )}
        <DialogActions>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button type="submit" variant="primary" disabled={!valid}>
            {submitLabel}
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  )
}

function selectStem(input: HTMLInputElement) {
  const dot = input.value.lastIndexOf('.')
  input.setSelectionRange(0, dot > 0 ? dot : input.value.length)
}
