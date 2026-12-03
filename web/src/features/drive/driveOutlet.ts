import { useOutletContext } from 'react-router'

export interface DriveOutletContext {
  /** Steigt bei jeder Änderung an den Daten; Ansichten laden dann neu. */
  revision: number
  refresh: () => void
}

export function useDriveOutlet(): DriveOutletContext {
  return useOutletContext<DriveOutletContext>()
}
