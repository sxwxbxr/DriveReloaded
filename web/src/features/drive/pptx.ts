import JSZip from 'jszip'

/** Lage auf der Folie als Anteil von Breite und Höhe (0 bis 1). */
export interface Box {
  x: number
  y: number
  w: number
  h: number
}
export interface Paragraph {
  text: string
  /** Schriftgrösse als Anteil der Folienbreite. */
  size: number
  bold: boolean
  align: 'left' | 'center' | 'right'
  /** `#rrggbb` */
  color: string
}
export interface Cell {
  text: string
  bold: boolean
  color: string
  fill?: string
}
export type SlideItem =
  | { kind: 'text'; box: Box; paragraphs: Paragraph[]; fill?: string }
  | { kind: 'image'; box: Box; src: string }
  | { kind: 'table'; box: Box; rows: Cell[][]; size: number }
export interface Slide {
  background: string
  items: SlideItem[]
}
export interface Deck {
  /** Breite durch Höhe. */
  ratio: number
  slides: Slide[]
}

const IMAGE_TYPES: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  bmp: 'image/bmp',
}
const POINT_EMU = 12700
const WHITE = '#ffffff'
/** Schriftgrösse in Tabellen ohne eigene Angabe (PowerPoint-Standard). */
const TABLE_POINTS = 18

/** Farbnamen des Designs (`dk1`, `accent1`, …) → `#rrggbb`, über die Zuordnung des Masters (`tx1` → `dk1`). */
type Colors = (name: string) => string | undefined

interface Part {
  doc: Document
  rels: Map<string, string>
}

/**
 * Liest Text, Bilder und Tabellen jeder Folie mit Lage und einfachen Farben (Volltöne von Text,
 * Formen, Zellen und Hintergrund). Diagramme, Formumrisse und Effekte fehlen.
 * shortcut: Verläufe nur mit ihrer ersten Farbe, Helligkeitsänderungen (lumMod) ignoriert; ausbauen, wenn Folien sichtbar anders wirken.
 */
export async function readDeck(data: Blob | ArrayBuffer): Promise<Deck> {
  const zip = await JSZip.loadAsync(data)
  const presentation = await readPart(zip, 'ppt/presentation.xml')
  const size = presentation.doc.getElementsByTagName('p:sldSz')[0]
  const width = Number(size?.getAttribute('cx')) || 12192000
  const height = Number(size?.getAttribute('cy')) || 6858000
  const slides: Slide[] = []
  for (const id of presentation.doc.getElementsByTagName('p:sldId')) {
    const path = presentation.rels.get(id.getAttribute('r:id') ?? '')
    if (path) slides.push(await readSlide(zip, path, width, height))
  }
  return { ratio: width / height, slides }
}

async function readSlide(zip: JSZip, path: string, width: number, height: number): Promise<Slide> {
  const slide = await readPart(zip, path)
  // Platzhalter ohne eigene Lage erben sie vom Layout und dieses vom Master.
  const layout = await readLinked(zip, slide, 'slideLayout')
  const master = layout && (await readLinked(zip, layout, 'slideMaster'))
  const inherited = [layout, master].filter((part): part is Part => part !== null)
  const colors = designColors(master, master && (await readLinked(zip, master, 'theme')))
  const text = colors('tx1') ?? '#000000'
  const styles = {
    title: levelOne(master, 'p:titleStyle', colors, text),
    body: levelOne(master, 'p:bodyStyle', colors, text),
    other: levelOne(master, 'p:otherStyle', colors, text),
  }
  const items: SlideItem[] = []

  const visit = async (parent: Element) => {
    for (const el of parent.children) {
      // shortcut: Gruppen werden ohne eigene Verschiebung gelesen, ausbauen wenn verschobene Gruppen falsch liegen.
      if (el.tagName === 'p:grpSp') await visit(el)
      const box = boxOf(el) ?? boxOf(placeholderIn(el, inherited))
      if (!box) continue
      const toBox = { x: box.x / width, y: box.y / height, w: box.w / width, h: box.h / height }
      if (el.tagName === 'p:sp') {
        const ph = el.getElementsByTagName('p:ph')[0]
        const base = !ph ? styles.other : /title/i.test(ph.getAttribute('type') ?? '') ? styles.title : styles.body
        // Formen mit Designvorlage (p:style) geben die Schriftfarbe vor, z. B. weiss auf farbiger Fläche.
        const fontRef = colorOf(child(el, 'p:style')?.getElementsByTagName('a:fontRef')[0], colors)
        const paragraphs = paragraphsOf(el, width, { ...base, color: fontRef ?? base.color }, colors)
        const fill = shapeFill(el, colors)
        if (paragraphs.some((p) => p.text) || fill) items.push({ kind: 'text', box: toBox, paragraphs, ...(fill && { fill }) })
      } else if (el.tagName === 'p:graphicFrame') {
        const table = el.getElementsByTagName('a:tbl')[0]
        if (table) items.push({ kind: 'table', box: toBox, ...tableOf(table, width, colors, text) })
      } else if (el.tagName === 'p:pic') {
        const src = await imageOf(zip, el, slide.rels)
        if (src) items.push({ kind: 'image', box: toBox, src })
      }
    }
  }
  const tree = slide.doc.getElementsByTagName('p:spTree')[0]
  if (tree) await visit(tree)
  // Hintergrund: Folie, sonst Layout, sonst Master.
  const background = [slide, ...inherited].map((part) => backgroundOf(part.doc, colors)).find(Boolean) ?? colors('bg1') ?? WHITE
  return { background, items }
}

function backgroundOf(doc: Document, colors: Colors): string | undefined {
  const bg = doc.getElementsByTagName('p:bg')[0]
  if (!bg) return undefined
  const props = child(bg, 'p:bgPr')
  return props ? fillOf(props, colors) : colorOf(child(bg, 'p:bgRef'), colors)
}

/** Volltonfüllung einer Form; ohne eigene Angabe die aus der Designvorlage (p:style), ausser bei `a:noFill`. */
function shapeFill(shape: Element, colors: Colors): string | undefined {
  const props = child(shape, 'p:spPr')
  if (props && child(props, 'a:noFill')) return undefined
  const own = props && fillOf(props, colors)
  if (own) return own
  const ref = child(shape, 'p:style')?.getElementsByTagName('a:fillRef')[0]
  return ref && ref.getAttribute('idx') !== '0' ? colorOf(ref, colors) : undefined
}

/** Erste Farbe einer Füllung (Vollton oder Verlauf) direkt unter `parent`. */
function fillOf(parent: Element, colors: Colors): string | undefined {
  const solid = child(parent, 'a:solidFill')
  if (solid) return colorOf(solid, colors)
  const stop = child(parent, 'a:gradFill')?.getElementsByTagName('a:gs')[0]
  return colorOf(stop, colors)
}

/** Farbe des ersten Farbelements unter `el`: feste Farbe, Systemfarbe oder Designfarbe. */
function colorOf(el: Element | undefined, colors: Colors): string | undefined {
  for (const c of el?.children ?? []) {
    if (c.tagName === 'a:srgbClr') return hex(c.getAttribute('val'))
    if (c.tagName === 'a:sysClr') return hex(c.getAttribute('lastClr'))
    if (c.tagName === 'a:schemeClr') return colors(c.getAttribute('val') ?? '')
  }
  return undefined
}

function hex(value: string | null): string | undefined {
  return value && /^[0-9a-f]{6}$/i.test(value) ? `#${value.toLowerCase()}` : undefined
}

/** Farben des Designs; `tx1`/`bg1` usw. gehen über die Zuordnung `p:clrMap` des Masters. */
function designColors(master: Part | null, theme: Part | null): Colors {
  const scheme = new Map<string, string>()
  for (const el of theme?.doc.getElementsByTagName('a:clrScheme')[0]?.children ?? []) {
    const color = colorOf(el, () => undefined)
    if (color) scheme.set(el.tagName.replace(/^a:/, ''), color)
  }
  const map = master?.doc.getElementsByTagName('p:clrMap')[0]
  const defaults: Record<string, string> = { tx1: 'dk1', bg1: 'lt1', tx2: 'dk2', bg2: 'lt2' }
  return (name) => scheme.get(map?.getAttribute(name) ?? defaults[name] ?? name)
}

/**
 * Tabellenstile stehen meist nur als Kennung in der Datei. Die Kopfzeile bekommt daher wie im
 * Standardstil von PowerPoint die erste Akzentfarbe mit heller, fetter Schrift.
 * shortcut: übrige Stilteile (gestreifte Zeilen, Rahmenfarben) fehlen, ausbauen wenn Tabellen zu schlicht wirken.
 */
function tableOf(table: Element, width: number, colors: Colors, text: string): { rows: Cell[][]; size: number } {
  let points = 0
  const header = child(table, 'a:tblPr')?.getAttribute('firstRow') === '1' ? colors('accent1') : undefined
  const rows = [...table.getElementsByTagName('a:tr')].map((tr, r) =>
    [...tr.getElementsByTagName('a:tc')].map((tc) => {
      const run = tc.getElementsByTagName('a:rPr')[0]
      points ||= Number(run?.getAttribute('sz')) / 100 || 0
      const props = child(tc, 'a:tcPr')
      const styled = r === 0 && header !== undefined
      const fill = (props && fillOf(props, colors)) ?? (styled ? header : undefined)
      return {
        text: [...tc.getElementsByTagName('a:p')].map((p) => [...p.getElementsByTagName('a:t')].map((t) => t.textContent).join('')).join('\n'),
        bold: run?.getAttribute('b') === '1' || styled,
        color: colorOf(run && child(run, 'a:solidFill'), colors) ?? (styled ? (colors('lt1') ?? WHITE) : text),
        ...(fill && { fill }),
      }
    }),
  )
  return { rows, size: ((points || TABLE_POINTS) * POINT_EMU) / width }
}

function child(el: Element | undefined, tagName: string): Element | undefined {
  return [...(el?.children ?? [])].find((c) => c.tagName === tagName)
}

function boxOf(el: Element | undefined): { x: number; y: number; w: number; h: number } | null {
  // Tabellen und Diagramme (p:graphicFrame) tragen ihre Lage in p:xfrm.
  const xfrm = el?.getElementsByTagName('a:xfrm')[0] ?? el?.getElementsByTagName('p:xfrm')[0]
  const off = xfrm?.getElementsByTagName('a:off')[0]
  const ext = xfrm?.getElementsByTagName('a:ext')[0]
  if (!off || !ext) return null
  return { x: Number(off.getAttribute('x')), y: Number(off.getAttribute('y')), w: Number(ext.getAttribute('cx')), h: Number(ext.getAttribute('cy')) }
}

/** Gleicher Platzhalter im Layout oder Master: zuerst nach Nummer, sonst nach Art. */
function placeholderIn(el: Element, parts: Part[]): Element | undefined {
  const ph = el.getElementsByTagName('p:ph')[0]
  if (!ph) return undefined
  const idx = ph.getAttribute('idx')
  const type = ph.getAttribute('type') ?? 'body'
  for (const { doc } of parts) {
    const all = [...doc.getElementsByTagName('p:ph')]
    const match = all.find((other) => idx !== null && other.getAttribute('idx') === idx) ?? all.find((other) => (other.getAttribute('type') ?? 'body') === type)
    const shape = ancestor(match, 'p:sp')
    if (shape && boxOf(shape)) return shape
  }
  return undefined
}

function ancestor(el: Element | undefined, tagName: string): Element | undefined {
  for (let node = el?.parentElement; node; node = node.parentElement) if (node.tagName === tagName) return node
  return undefined
}

interface TextStyle {
  points: number
  align: string | null
  color: string
}

/**
 * Grösse und Ausrichtung der ersten Ebene aus den Textstilen des Masters.
 * shortcut: Vorgaben aus Layout und tieferen Ebenen fehlen, ausbauen wenn Folien sichtbar abweichen.
 */
function levelOne(master: Part | null, tagName: string, colors: Colors, text: string): TextStyle {
  const level = master?.doc.getElementsByTagName(tagName)[0]?.getElementsByTagName('a:lvl1pPr')[0]
  const defaults = level?.getElementsByTagName('a:defRPr')[0]
  const points = Number(defaults?.getAttribute('sz')) / 100
  return {
    points: points || (tagName === 'p:titleStyle' ? 44 : 18),
    align: level?.getAttribute('algn') ?? null,
    color: colorOf(child(defaults, 'a:solidFill'), colors) ?? text,
  }
}

function paragraphsOf(shape: Element, width: number, style: TextStyle, colors: Colors): Paragraph[] {
  return [...shape.getElementsByTagName('a:p')].map((p) => {
    const props = p.getElementsByTagName('a:rPr')[0] ?? p.getElementsByTagName('a:endParaRPr')[0]
    const points = Number(props?.getAttribute('sz')) / 100 || style.points
    const algn = p.getElementsByTagName('a:pPr')[0]?.getAttribute('algn') ?? style.align
    return {
      text: [...p.getElementsByTagName('a:t')].map((t) => t.textContent).join(''),
      size: (points * POINT_EMU) / width,
      bold: props?.getAttribute('b') === '1',
      align: algn === 'ctr' ? 'center' : algn === 'r' ? 'right' : 'left',
      color: colorOf(child(props, 'a:solidFill'), colors) ?? style.color,
    }
  })
}

async function imageOf(zip: JSZip, pic: Element, rels: Map<string, string>): Promise<string | null> {
  const path = rels.get(pic.getElementsByTagName('a:blip')[0]?.getAttribute('r:embed') ?? '')
  const type = IMAGE_TYPES[path?.split('.').pop()?.toLowerCase() ?? '']
  const file = path ? zip.file(path) : null
  // SVG bleibt aussen vor; ohne Typ (etwa EMF) kann der Browser das Bild nicht zeigen.
  if (!file || !type) return null
  return `data:${type};base64,${await file.async('base64')}`
}

async function readLinked(zip: JSZip, part: Part, kind: string): Promise<Part | null> {
  const path = part.rels.get(kind)
  return path ? readPart(zip, path) : null
}

/** Liest ein XML-Teil samt Beziehungen; diese sind nach Id und nach Art (letzter Teil des Typs) abgelegt. */
async function readPart(zip: JSZip, path: string): Promise<Part> {
  const doc = await readXml(zip, path)
  const rels = new Map<string, string>()
  const slash = path.lastIndexOf('/')
  const relsPath = `${path.slice(0, slash)}/_rels/${path.slice(slash + 1)}.rels`
  if (zip.file(relsPath)) {
    for (const rel of (await readXml(zip, relsPath)).getElementsByTagName('Relationship')) {
      if (rel.getAttribute('TargetMode') === 'External') continue
      // URL kodiert Leerzeichen und Umlaute; im ZIP stehen die Namen roh.
      const target = decodeURIComponent(new URL(rel.getAttribute('Target') ?? '', `file:///${path}`).pathname.slice(1))
      rels.set(rel.getAttribute('Id') ?? '', target)
      rels.set(rel.getAttribute('Type')?.split('/').pop() ?? '', target)
    }
  }
  return { doc, rels }
}

async function readXml(zip: JSZip, path: string): Promise<Document> {
  const file = zip.file(path)
  if (!file) throw new Error(`Teil fehlt: ${path}`)
  return new DOMParser().parseFromString(await file.async('string'), 'application/xml')
}
