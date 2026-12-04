/** `count` verschiedene Nummern unter `total`, aufsteigend. */
export function pickWords(total: number, count: number): number[] {
  const picked = new Set<number>()
  const random = new Uint32Array(1)
  while (picked.size < count) {
    crypto.getRandomValues(random)
    picked.add(random[0]! % total)
  }
  return [...picked].sort((a, b) => a - b)
}
