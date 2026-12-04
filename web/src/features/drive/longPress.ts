import { useRef, type MouseEvent, type PointerEvent } from 'react'
import type { DriveEntry } from '../../api/types'

const HOLD_MS = 500
const SLOP_PX = 10

/**
 * Langes Drücken mit dem Finger wählt aus, wie in Google Drive. iOS kennt dafür kein
 * `contextmenu`, Android schon; beides wird hier zu einer Auswahl und öffnet kein Menü.
 */
export function useLongPress(onLongPress: (entry: DriveEntry) => void) {
  const press = useRef<{ timer: number; x: number; y: number } | null>(null)
  const fired = useRef(false)

  const cancel = () => {
    if (press.current) window.clearTimeout(press.current.timer)
    press.current = null
  }

  return (entry: DriveEntry) => ({
    onPointerDown: (event: PointerEvent) => {
      if (event.pointerType !== 'touch') return
      cancel()
      fired.current = false
      const timer = window.setTimeout(() => {
        press.current = null
        fired.current = true
        onLongPress(entry)
      }, HOLD_MS)
      press.current = { timer, x: event.clientX, y: event.clientY }
    },
    onPointerMove: (event: PointerEvent) => {
      const start = press.current
      if (start && Math.hypot(event.clientX - start.x, event.clientY - start.y) > SLOP_PX) cancel()
    },
    onPointerUp: cancel,
    onPointerCancel: cancel,
    // Das Tippen, das auf das lange Drücken folgt, soll nicht zusätzlich öffnen.
    onClickCapture: (event: MouseEvent) => {
      if (!fired.current) return
      fired.current = false
      event.preventDefault()
      event.stopPropagation()
    },
    onContextMenuCapture: (event: MouseEvent) => {
      if (!press.current && !fired.current) return
      event.preventDefault()
      event.stopPropagation()
    },
  })
}
