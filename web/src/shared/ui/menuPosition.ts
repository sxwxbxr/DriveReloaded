export interface Point {
  x: number
  y: number
}

export interface Size {
  width: number
  height: number
}

const EDGE_GAP = 8

/**
 * Setzt ein Menü an die Mausposition und schiebt es zurück in den sichtbaren Bereich,
 * wenn es rechts oder unten überstehen würde.
 */
export function placeMenu(anchor: Point, menu: Size, viewport: Size): Point {
  const maxX = viewport.width - menu.width - EDGE_GAP
  const maxY = viewport.height - menu.height - EDGE_GAP
  return {
    x: Math.max(EDGE_GAP, Math.min(anchor.x, maxX)),
    y: Math.max(EDGE_GAP, Math.min(anchor.y, maxY)),
  }
}
