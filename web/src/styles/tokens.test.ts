import { describe, expect, it } from 'vitest'
import raw from './tokens.css?raw'

const css = raw.replace(/\/\*[\s\S]*?\*\//g, '')
const supportsAt = css.indexOf('@supports')
const declarations = (part: string) => new Map([...part.matchAll(/(--[\w-]+): ([^;]+);/g)].map((m) => [m[1]!, m[2]!]))

describe('tokens.css', () => {
  // Browser ohne light-dark() verwerfen die ganze @supports-Regel; dann muss jede Farbe hell vorbelegt sein.
  it('gives every light-dark token the same light value as a plain fallback', () => {
    const fallback = declarations(css.slice(0, supportsAt))
    const themed = declarations(css.slice(supportsAt))
    expect(themed.size).toBeGreaterThan(20)
    for (const [name, value] of themed) {
      const light = value.replace(/light-dark\(((?:[^(),]|\([^)]*\))+),.*\)/, '$1').trim()
      expect(fallback.get(name), name).toBe(light)
    }
  })

  it('uses light-dark only inside the @supports rule', () => {
    expect(css.slice(0, supportsAt)).not.toContain('light-dark(')
  })
})
