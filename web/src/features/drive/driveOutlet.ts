import { useOutletContext } from 'react-router'
import type { Account } from '../../api/types'

export interface DriveOutletContext {
  /** Steigt bei jeder Änderung an den Daten; Ansichten laden dann neu. */
  revision: number
  refresh: () => void
  /** `null`, solange `/me` lädt oder fehlschlägt. */
  account: Account | null
}

export function useDriveOutlet(): DriveOutletContext {
  return useOutletContext<DriveOutletContext>()
}
